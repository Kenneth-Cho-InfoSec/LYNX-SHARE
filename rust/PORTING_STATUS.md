# Porting status

## Audit note (2026-12-15)

- Ran `rust/scripts/coverage.sh` (from `rust/`):

```
area                  files        lines coverage
src/core         723/1017   354922/489731      72%
src/engine        88/149    51036/78937       64%
src/ui           207/426    170551/487233      35%
src/platform      25/25      6324/6324       100%
src/plugin         8/8       1393/1393       100%
src/bridge         1/1        145/145        100%
src/flp            4/4       3534/3534       100%
TOTAL           1056/1630   587905/1067297      55%
```

- Totals: 1056/1630 C++ files (65%), 587905/1067297 lines (55%); up from 1010/1630 files and 52% lines in the previous note. (Coverage moved 1023 → 1056 files during these audits — concurrent edits.) Unported lines by area: `src/ui` 316682, `src/core` 134809, `src/engine` 27901.
- Re-verified 2026-12-15T16:12Z: coverage unchanged (1056/1630 files, 587905/1067297 lines, 55%).
- Stub audit (grep of `todo!()`, `unimplemented!()`, `panic!("not implemented")`, `TODO`, `FIXME`, `stub` over `crates/**/*.rs|toml|md`): **0 real stubs**. 46 raw marker hits, all prose or test material:
  - `lynx-engine-d` 16: the local variable `stub` in `live_session.rs` entity pruning (not a stub).
  - `lynx-parity` 11: the audit's own detector and its test fixtures (`audit.rs` deliberately contains `todo!()` etc. as scan input).
  - `lynx-core-g` 3, `lynx-ui-d` 2, `lynx-instruments` 2, `lynx-engine-j` 2, `lynx-engine-i` 2, `lynx-editors` 2, `lynx-engine-h` 1, `lynx-dsp-d` 1, `lynx-dsp-c` 1, `lynx-core-j` 1, `lynx-core-i` 1, `lynx-codecs-c` 1: `PORTING.md` prose or comments.
  - A case-insensitive second pass added only false positives: BFS-stack variables named `todo` (`lynx-core-e`), `AdrStatus::Todo` / `Status::Todo` enum values, and parity-audit internals.
- Known failing tests (synctest logs 2026-12-15 15:27-15:28Z: 2648 passed, 9 failed; since-fixed entries pruned as they are verified). Seven since fixed 2026-12-15 and excluded: `lynx-core-j` `video_tracks::tests::wav_cache_decisions_property`; `lynx-dsp-f` `property_tests::drumaxx::channel_laws`; `lynx-tools` `modrender_matches_cpp_modrender` (full suite green); `lynx-fx` `pocket_super_saw::tests::engine_slide_modwheel_bend_and_porta` (100 passed); `lynx-instruments` both `wired_synth_*` tests (27 passed, C++ oracle assertions); `lynx-editors` `gms_mobile::tests::property_transpose_law_matches_pitch` (**re-verified 2026-12-15T15:42Z**: `test gms_mobile::tests::property_transpose_law_matches_pitch ... ok` / `test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 49 filtered out; finished in 0.64s`). Remaining **2 unverified** (re-runs 2026-12-15T15:42Z codecs-b-blocked, 15:46-15:47Z dsp-e-blocked after codecs-b went green; retried once each — see Compile note):
  - `lynx-engine-host` `preview_player::tests::loops_and_applies_browser_volume_and_range_fade` (`crates/lynx-engine-host/src/preview_player.rs:314`): left 0.15 right 0.5 (synctest2).
  - `lynx-engine-host` `sample_library::tests::wav_decodes_by_extension_and_signature_and_caches` (`crates/lynx-engine-host/src/sample_library.rs:84`): attempt to multiply with overflow (synctest2).
- Workspace compile state (2026-12-15T16:16:01Z, `TMPDIR=/home/kenneth/.cache/tmp cargo check --workspace`): **FAIL**, 1 crate. `lynx-app` (2 errors, both `crates/lynx-app/src/rack.rs`): E0502 cannot borrow `r` as immutable because it is also borrowed as mutable at :572:44 and :583:52 (mutable borrow from :413 `let c = &mut r.chains[ci];`). Unchanged from 16:15Z. Log: `/home/kenneth/.cache/tmp/cargo-check-audit-161603.txt`. `cargo test --workspace --no-run` not run (workspace not green).
- Compile note (dated, **stale**, superseded by the workspace check above): direct re-runs 2026-12-15T15:40-15:42Z — `cargo test -p lynx-engine-host` failed to compile twice (retry once): attempt 1 `could not compile lynx-codecs-b (lib) due to 46 previous errors` (E0308 mismatched types, E0425/E0433 `StbError`, E0277); attempt 2 `lynx-codecs-b` 44 errors + `lynx-core` 2 errors (E0599 `assign`, e.g. `crates/lynx-core/src/song/trackstates.rs:303`). No engine-host test ran. Follow-up `cargo check -p lynx-codecs-b` 2026-12-15T15:43Z: still red, now **2 errors** — E0600 `crates/lynx-codecs-b/src/pushdata.rs:605` (cannot apply `!` to `Result<(), StbError>`), E0277 `crates/lynx-codecs-b/src/vorbis.rs:1515` (``?`` couldn't convert `()` to `StbError`); engine-host tests not re-run per gate. Re-checks: 15:44:35Z **1 error** (E0277 `vorbis.rs:1515` only, E0600 fixed); **15:46:17Z `cargo check -p lynx-codecs-b` GREEN** (`Finished dev profile`). Engine-host targeted re-run 15:46-15:47Z then blocked by `lynx-dsp-e`: 2× E0308 `crates/lynx-dsp-e/src/vocodex.rs:3385,3386` (chained assignment), retried once still red — no engine-host test ran. Follow-ups: `cargo check -p lynx-dsp-e` 15:48-15:51Z — `vocodex.rs:3385,3386` E0308s fixed; `cargo check -p lynx-codecs-b` **GREEN 2026-12-15T15:52:38Z** (`Finished dev profile`, 13.00s). Engine-host targeted re-runs 15:53-15:55Z then blocked successively by mid-edit deps: `lynx-engine` 9→4 errors (own check green 15:54:32Z), `lynx-core-g` 4 errors (`gen` keyword/`assign`), `lynx-fx` 2 errors (`cast cannot be followed by a method call`, `crates/lynx-fx/src/pocket_multi_fx.rs:122,127` at 15:55:18Z). Re-checks `cargo check -p lynx-fx` 15:56:15-15:56:56Z unchanged (2 cast errors), then **GREEN 2026-12-15T15:57:44Z** (`Finished dev profile`, 10.26s). Engine-host targeted runs 15:57:44-15:58:38Z blocked by `lynx-core-g`: 2× E0599 `no method named assign for Vec<u8>` at `crates/lynx-core-g/src/soundfont_program.rs:246,250` (retried once, still red; re-checked 15:58:54Z). Engine-host test fixes applied by owning session remain unverified — no engine-host test ran. Re-check `cargo check -p lynx-core-g` 2026-12-15T15:59:57Z: red via dependency `lynx-dsp` — `could not compile lynx-dsp (lib) due to 18 previous errors`, all in `crates/lynx-dsp/src/fruity_delay_bank.rs` (E0499 ×15, E0502 ×2, E0308 at 617); core-g's own soundfont errors not reached. Chain re-check: `cargo check -p lynx-dsp` **GREEN 2026-12-15T16:01:39Z** (35.96s); `cargo check -p lynx-core-g` 16:02:00Z blocked by `lynx-engine` — 4 errors, all `crates/lynx-engine/src/rack_render.rs` (E0428 :3926, E0433 :2010, E0308 :2029, E0004 :2046). Chain re-check: `cargo check -p lynx-engine` **GREEN 2026-12-15T16:02:50Z** (2.95s); `cargo check -p lynx-core-g` 16:02:51Z red on its own errors — 2× E0599 `assign` at `crates/lynx-core-g/src/soundfont_program.rs:246,250`. Re-checks blocked by dependency `lynx-core`: 16:03:59Z 3 errors (E0583 `crates/lynx-core/src/lib.rs:10`, E0432 `crates/lynx-core/src/extrasdefaults.rs:12`, E0308 `extrasdefaults.rs:165`); **16:05:12-16:06:00Z 2 errors** (E0308 fixed; E0583 + E0432 unchanged); **16:07:39Z 1 error** (E0583 fixed; E0432 `extrasdefaults.rs:12` remained), then `cargo check -p lynx-core` **GREEN 2026-12-15T16:09:14Z** (31.27s); `cargo check -p lynx-core-g` 16:09:44Z blocked by `lynx-core-d` — E0277 `[f64]` indexed by `i32` at `crates/lynx-core-d/src/newtone.rs:925:15` (1 error). Tests not run (gate). Core-g own status not reached. Tests not run (gate). Earlier `/home/kenneth/.cache/tmp/fulltest-sweep.txt` (15:37Z) showed only a `lynx-dsp` syntax error and no test-result lines. Workspace state unverified until a fresh run.
- Superseded: the 2026-12-14 per-crate `cargo test --no-run` sweep (**31 OK, 39 FAIL**; roots `lynx-fx` E0689 `mixsuite.rs:350`, `lynx-effect-registry` E0425 `lib.rs:3774`, `lynx-platform` E0308 `speech_dialog.rs:171`, `lynx-codecs-b` E0308 x2 `lib.rs:456`) — none of those errors appear in the 2026-12-15 logs.
- Caveat: another session is editing `rust/crates` concurrently (coverage moved 1023 → 1056 files during these audits). Treat any blocker/failure list as a snapshot and re-run before acting.
- Next 10 highest-value unported targets (2026-12-15; unported C++ by line count, excluding pure data tables such as `src/ui/i18n/*.h`, `LogoData.h`, `JsfxPackData.h`; `PlaylistComponent.cpp` and `Harmor.cpp` are now ported):
  1. `src/ui/PianoRollComponent.cpp` (9244)
  2. `src/core/RackRenderer.cpp` (9236)
  3. `src/ui/BrowserComponent.cpp` (8218)
  4. `src/core/SytrusEngine.cpp` (5723)
  5. `src/ui/ChannelRackComponent.cpp` (5360)
  6. `src/core/WavetableSynth.cpp` (4617)
  7. `src/ui/ClipGridComponent.cpp` (4484)
  8. `src/ui/SlicexEditor.cpp` (4170)
  9. `src/core/EchoSuite.cpp` (4153)
  10. `src/ui/Toolbar.cpp` (4135)
  Runners-up: `src/ui/RackEditor.cpp` (4090), `src/core/LynxVerbs.cpp` (3930), `src/ui/SimpleDock.cpp` (3860), `src/ui/VisualEditors.cpp` (3822), `src/ui/NewtoneEditor.cpp` (3481). (`Ogun.cpp` now ported.)

## lynx-formats

- **ported**: `Gzip`, `Inflate` (the DEFLATE support Gzip/Zip need), `XmlLite`, `ZipLite`, `flp/Flp` (FL Studio
  project reader), `flp/FlpWrite` (its writer), `FlmFormat` (FL Studio Mobile reader + writer), `BandFormat`
  (GarageBand song reader, XML/binary property lists, EXS instrument files), the model boundary
  (`ProjectSink` / `ProjectSource` traits + the complete in-memory `MemoryProject`), `BandImport`,
  `ModuleImport` for the MOD, XM, S3M and IT families, `FlpImport` / `FlpExport` (the .flp project mapping to and from
  the boundary), `FlmImport` / `FlmExport` (the .flm mapping on top of `FlmFormat`), and `AlsImport` /
  `AlsExport` (the Ableton Live Set XML, with the `AlsDevices` families kept as named device kinds and every
  parameter Live saved), `BlxImport` (BandLab JSON), `LmmsImport` (.mmp / .mmpz) and `DawProject` (the ZIP +
  XML exchange format, import and export).
- **model boundary** (`src/model.rs`): song info (with metadata), markers (with FL's full action set), tracks
  (with kind, mute and arrangement), track mixer values, samples, instruments (a named kind plus every parameter,
  zones with key/velocity ranges, tune, pan, volume / panning envelopes), channels (mute/solo/volume/pan/kind),
  mixer values, mixer inserts (name, colour, flags, routes, effect slots with their named kind, state and
  parameters), patterns and notes (fine pitch, release, Mod X/Y, group, mute, slide, porta), pattern/audio/
  automation clips (with fades, gain, stretch, mute), automation lanes with a typed target, and sections. Every
  sink operation is visible through the source side; the engine's `Song` adapter can implement the same traits.
- **importers/exporters**:
  - `ModuleImport` (MOD family: ProTracker / Soundtracker; XM: FastTracker 2; S3M: Scream Tracker 3; IT:
    Impulse Tracker): header and sample headers, packed pattern cells, XM instrument/sample headers with
    delta-decoded sample data and envelopes, S3M parapointers / packed patterns / default pans, IT instruments
    (old and new) with keymaps and envelopes, IT pattern masks with their last-value reuse, IT214/IT215
    compressed samples (the `itsex` bit-stream decoder, 8- and 16-bit, mono and stereo), notes with their life
    (next note / note cut / key off), the shared order walk (position jumps, breaks, pattern loops and delays,
    speed/tempo, each format's own effect numbering), the per-tracker quirk set (ProTracker's first-frame
    rules, FT2's ramp and separate porta memories, S3M's unipolar square and arpeggio memory, IT's half /
    inverted vibrato and unified slide memory, fine slides, retrigger and envelope-reset rules), a tick player
    that applies arpeggio, vibrato, tremolo,
    volume slides, portamento up/down/tone-porta, note delay/cut, key-off, retrigger and the XM/IT instrument
    envelopes to the sounding channels and writes its pitch / volume / pan / retrigger curves as automation
    lanes (`PARAM_PITCH_CENTS` / `PARAM_VOLUME` / `PARAM_PAN` / `PARAM_RETRIG`), sample offsets on the notes
    (`NoteInfo::sample_offset`), pattern clips and the summary.
  - `BandImport`: the track mapping (instrument / drum kit / user Sampler / audio), regions → patterns or audio
    clips, notes with drum-key routing, fader/pan/mute, markers, signature changes and the Sections lane, the
    missing-file report, and the package reader (`import_band_package`).
  - `AlsImport` / `AlsExport`: the Live set XML (gzip), track and return ordering, device chains as named kinds
    with all their parameters, MIDI / audio arrangement clips, automation envelopes linked by `PointeeId`,
    locators and the loop brace. Device conversions the boundary can express are done: multisample zones with
    key / velocity ranges, tuning and sustain loops; Simpler's volume envelope, filter (with its envelope),
    pitch envelope, LFO and playback mode; Operator's four oscillators and globals as named parameters; Drum
    Rack pads as zones; effect / instrument kinds named from Live's device tags; a device's `On` state as its
    enabled flag; group tracks with their output routing (`AudioOutputRouting` / `TrackGroupId`) both ways;
    several channels on one track (each instrument device is a channel); return-track automation; the set's
    artist / comments; track kind and arrangement, marker actions and signatures, and insert indices (so return
    gaps survive) as `Lynx*` attributes; and the clip fields Live has no element for (offset, mute, pitch,
    stretch, reverse, fade tension) on a `LynxClip` element.
  - `BlxImport`: the revision JSON (its own small JSON reader), tracks and regions as audio clips or MIDI
    patterns, effects as named kinds with their parameters, volume / pan automation lanes, key and meter.
  - `LmmsImport`: .mmp XML and .mmpz (length + zlib), Song-Editor instrument / Beat+Bassline / sample /
    automation tracks, clips as patterns, audio clips and automation lanes, the FX mixer as inserts, and each
    instrument / effect as its named kind with its parameters.
  - `DawProject`: ZIP + `project.xml` / `metadata.xml`, tracks and channels as tracks / inserts, devices as
    named kinds, arrangement clips as patterns, audio clips and automation lanes, markers; and the export
    (project.xml + metadata.xml in a ZIP) with a parse→import round trip.
- **boundaries**: the C++ importers drive engine objects that are not in this crate. For `ModuleImport` the C++
  drives libxmp-lite's *player* and samples its per-frame pitch and volume. This crate ports the effect laws that
  move a sounding note (arpeggio, vibrato, tremolo, volume slides, porta up/down/tone-porta, note delay/cut,
  key-off), retrigger (as a mark lane) and the XM/IT instrument envelopes, and writes them as pitch / volume /
  pan / retrigger automation plus the note's sample offset, with each tracker's own quirk rules in the LFO and
  frame handling; the summary still carries the C++ report's classification of every effect. S3M / IT are decoded here too (their loaders and sample decompressor
  are ported). For `BandImport` the built-in synth is a named
  preset (`InstrumentInfo::preset`) rather than engine parameter data, and the instrument/effect plugins are
  reported as not converted, as the C++ report does.
- **tested**: `cargo test -p lynx-formats` → 187 passing unit tests:
  - gzip CRC/round trip and a corrupted-byte rejection; XML DOM (entities, CDATA, BOM, UTF-8 values, errors);
    ZIP write→read round trip, the deflated foreign-writer fixture, CRC detection and truncation.
  - FLP: write→parse round trip, trial-save scrambling byte-for-byte against an independent implementation,
    automation-clip/LFO round trip, an automation lane surviving export→parse→import, mixer-preset detection,
    version/record-size/control-id/readSavedVersion.
  - FLM: write→parse round trip of a full project (channel name, instrument kind and parameters, effect module
    kind and bypass, note key / length / pan, mixer level / pan / mute, clip offset), module registry,
    colour↔hue, racks-only mode.
  - GarageBand format: XML and binary plists, EXS zones, song header tempo/sample rate, `projectData`
    extraction (raw and plist-wrapped), metadata application, key names.
  - Model: every `ProjectSink` operation is visible through `ProjectSource`.
  - ModuleImport: a built MOD (sample data, instrument zone, channel, note with its cut-derived length, clip,
    tempo), order jump/break making two clips and detecting the loop, a built XM (delta-decoded sample,
    keymap range, envelope, note velocity, clip), built S3M and IT modules (packed patterns, sample data, note,
    tempo change, clip), the IT bit-stream decompressor on a delta-coded block (and its truncation error), the
    tick player's applied effects (a MOD with arpeggio / volume slide / vibrato / porta up becoming pitch and
    volume curves, its 9xx offset memory and E9x retrigger lane, an XM whose instrument volume envelope shapes the
    volume curve, an S3M with arpeggio + volume slide and its J00 arpeggio memory, an IT with arpeggio), the
    per-tracker LFO tables, one test per quirk (IT unified slide memory, FT2's separate porta memory,
    fine pitch / volume slides, stray tone-portamento), an ALS export→parse→import round trip of mixer volume / pan
    automation, and every prefix of a MOD / XM / S3M / IT cut without a panic (plus garbage
    headers and impossible instrument counts); a fuzz-style pass of deterministic truncations and byte flips of
    MOD / XM / S3M / IT / FLP / ALS files, which must return an error rather than panic.
  - BandImport: preset/drum classification, the fader curve inverse, a full track/region/marker import, and the
    package error path.
  - FlpImport: metadata, channels/samples/instruments (with FL's parameters), PPQ-rescaled patterns and notes,
    markers with FL actions, mixer inserts with effect slots, automation clips with their links and pattern
    control events, and every arrangement's playlist clips.
  - FlpExport: the inverse mapping and a write→parse→import round trip.
  - FlmImport: channels/racks as mixer inserts, generator and effect modules as named kinds with parameters,
    kit samples as zones, and note/drum/audio/automation lanes.
  - FlmExport: the inverse mapping and a write→parse→import round trip.
  - ALS: Live's time-signature code, its 70-colour table and VST3 id layout; a full set import (tracks, returns,
    master, devices as named kinds with every parameter and their automation target ids, MIDI and audio clips,
    automation envelopes, locators and the loop brace); Simpler's multisample ranges / loop / envelope;
    Operator oscillator / Simpler filter-pitch-LFO / device on-state mapping; a group track's output routing
    round trip; and an export→parse→import round trip.
  - BLX: the JSON reader, a revision's tracks / samples / effects / automation, and a full import (audio region,
    looped MIDI region from a real MIDI file, effect, automation).
  - LMMS: a full project (instrument with its device parameters, pattern notes, step note, sample clip, automation
    lane, FX mixer with an effect and a send, loop brace, notes text), tempo automation, chord stacking and the
    arpeggiator, the Fast Lookahead Limiter as a Utility (input gain) + Limiter with its cutoff envelope, sample
    tracks, the .mmpz zlib path, and the error path.
  - DawProject: a full project (metadata, tempo/meter, tracks, devices, MIDI notes with every note field,
    audio file from the ZIP, automation points, marker), and an export→parse→import round trip of the notes,
    pattern name / length and every clip field.
- **remaining**: the deeper device-specific DSP conversions of the ALS / LMMS / DAWproject device families
  (every device is kept as its named kind with all its saved parameters; mappings the boundary can express are
  done, the rest is reported). The tracker player's effect, memory, fine-slide, retrigger, envelope, cut-reset
  and stray tone-portamento rules are ported, including the sample-end stop (a non-looping sample's decoded
  length and rate are passed to the player).

## lynx-core

`cargo test -p lynx-core`: 300 tests, all green.

Done: the foundational modules (VideoTime, Adr, FlCurve, MidiOut, MidiControls, Preferences,
NoteCurves, Timecode, TypedNumber, CountIn, AutomationModes, SortOnce, NoteNames, CowVector,
LazyFloats, MidiGenerateOptions, PianoKeys, SampleFiles, TypedValue) and the Song.h model in
`src/song/`: `meter.rs`, `values.rs`, `note.rs`, `marker.rs`, `clip.rs`, `automation.rs` (incl.
AutomationLfo / Automation and the automation-point edits), `pattern.rs` (with its step and length
methods), `project.rs` (incl. PlayMode), `links.rs` (incl. Modulator), `channel.rs`
(InstrumentKind, PluginRef, sampler / synth settings, ChannelDef), `mixer.rs` (EffectKind,
EffectSlot, PatcherDoc, RackDoc, MixerTrack, Vca, MixSnapshot), `playlist.rs`, `video.rs`
(VideoTrack / VideoSettings, their helpers and `ticksForSeconds`), `tempomap.rs`, `fade_defaults.rs`,
`patternblocks.rs` (the model / Playlist tools), `sections.rs`, `session_ids.rs`, `songstats.rs`,
`songwrap.rs`, `synthparams.rs`, `samplerparam.rs`, `songbytes.rs`, `songfade.rs`, `pdc.rs` (the
plan), `markerplan.rs` (playback plan and marker commands), `voltage.rs` (the Voltage
Controller's state), `arrangeops.rs`, `rangeedit.rs`, `chordlane.rs` (the model and time commands),
`noteedit.rs` (the Playlist time commands and track folders), `mixerops.rs` (the insert
allocation), `history.rs` (describeChange), `eventedit.rs`, `engineparams.rs` (the EngineParam model), `controlsurface.rs` (the whole of `ControlSurface.{h,cpp}`'s pure part: the panel controls, their published values, Dashboard MIDI read / write, and the FL Control Surface / Dashboard state parsers), and `playlistops.rs` (the whole of `PlaylistOps.{h,cpp}`: clip properties, BBT text, arrangement merge / move / duplicate, cut-at-position, track modes and header drops, audio clip repair / sample replace, automation clip placement and automation lanes, the automatic Playlist-track/mixer-insert linking with its report, snapshot, mute / name / colour following and take pairing), `rackops.rs` (the whole of `RackOps.{h,cpp}`: palette, pattern add / clone / split / transpose / move / hygiene, the step sequencer, channel sorting and selection, channel permutation / cloning / insertion / removal, insert allocation, the Misc tab laws, the rack clipboard, step position text and the audio-clip macros), `trackclips.rs` (the whole of `TrackClips.{h,cpp}`: the selector switch, track-clip ownership, pencil rule, clip naming / colouring, unique copies, clipboard carry / materialize, use counts and collection, owner tracks, adopt / release, identical-clip merge, bus tracks, and Track-only mode's follow-tracks), `noterepeat.rs` (FL's rate table, strikes and velocity bend), `noteconditions.rs` (conditions, cycles, presets and ratchets as notes), `notechance.rs` (the stateless chance hash, probability groups, velocity range and realised notes), `nolength.rs` / `stepslide.rs` (FL's notes of no length and their play rules), `groove.rs` (the groove pool, slot maths, accents, commit / extract and LYNX's own bank), `clipenv.rs` (audio clip envelopes, their edit helpers, Live's gain law and FL automation baking), `clipops.rs` (joins, automatic crossfades, tempo following, fade / tension curves, gain helpers, mute tools, FL's create-crossfade, and the sample-file tools: the audio file timing laws, pitch / reverse of audio clips, channel pitch with clip rescale, make-unique, merge / track merge, source selection, normalize / group gain, Automate panning / volume and Crossfade with; only the SamplePrecompute-backed clip span is absent), `chordlane.rs` (the model, time commands and the follow law: pitch classes, `follow` and `played_key`), `scheduler.rs` (the whole of `Scheduler.{h,cpp}`: the fixed-capacity `EventBuffer` with FL's ordering, `ScheduledNotes` with ids, held step notes, channel moves / forget / adopt and the due-note safety net, pattern-loop and Playlist scheduling with swing / shift / gate, grooves, chances / conditions, note repeats, no-length notes, curves, clip pass repeats, truncation, takeover, resume, the ScheduleIndex with its time buckets, clip play rules and host transport views), `groove.rs` (also the two XML readers `parseAgr` / `fromGrooveElement` on lynx-formats' XML DOM), and `song.rs`: the complete `Song` struct with
its defaults, arrangements (select / add / remove), markers / sections / chords, target and clip-list
passes, performance zone, slot activity, initial values, channel and pattern removal, song length,
bars, the mixer insert allocation, the routing group (routes / levels / pre / canRoute / setRoute /
mixerOrder / soloAudible), effect-slot swap / remove and instance repair, Fruity Send and hosted
Connections, automation target values (read / write / base / apply; the Voltage Controller's
parameters too), tempo seconds, makeDefault, makeExportSong, makeBounceSong and applyBounce. TrackEq's conversion laws, cutFadeTicks, splitClip
and swingDelay are in too.

Remaining: the instrument-specific branches of `targetValue` / `setTargetValue` (envelope
controller, Soundfont, the FL engines of ModelParams), save/load and metadata, and the modules
ModelParams (its per-engine tables), the rest of MixerOps / NoteEdit, Performance, ClipLauncher,
SessionOps, TrackerGrid, plus the PatternBlocks tools that need RackOps / PlaylistTrackOps and
SectionOps, the SamplePrecompute-backed clip span of ClipOps, and the independent modules MidiImport,
WavPack, OggVorbis, Mp3Decoder, RemoteMap, PluginLayout, PianoRollTools and Gms. ValueMath is ported in lynx-platform;
LayoutStyle and UndoNames are in (`layoutstyle.rs`, `undonames.rs`, `controllerprofile.rs`).

Working notes: `rust/parity/song-port-notes.md`.

## lynx-dsp (continued)

`cargo test -p lynx-dsp` is green (136 tests).

- **ported / tested this round**:
  - `ren_dynamics.rs` (`RenDynamics.h`): the release tables, the shared `GainChain` (window
    minimum, follower, release, fixed-point boxcars), `Vox` (one-knob vocal compressor) and
    `DeEsser` (split / wide-band), with the fitted constants.
  - `effects.rs` (`Effects.h`, interface part): `EffectParams` (192 floats), `NoteMask`,
    `EffectParamInfo` / `EffectInfo` and the `Effect` trait with every method that needs no model
    type outside this crate. The slot/kind factories stay with `Song.h`.
  - `oversampler.rs` (`mixsuite::Oversampler` from `MixSuite.{h,cpp}`): the three half-band
    stages, pads and constant base-rate latency (55 samples), block-size independent.
  - `apex_limiter.rs` completed: `ApexLimiterEffect` (the `Effect` impl) with the base and
    oversampled cores, the true-peak guard, Unity / Audition / side chain / dither, the loudness
    meter, `info()` and `param_text()`; `latency_for` now takes `Oversampler::latency()`.
- **remaining**: the rest of `MixSuite.{h,cpp}` (strip effects), the rest of `Effects.{h,cpp}`,
  `SpaceVerb.h`, `EmphasisEngine.{h,cpp}`, `MinPhaseBand.h`, `EmberTape.h`, `Corrode.h`,
  `Soundboard.h`, `Platter.h`, `Timeprism.h`, `Harmonia.h`, `Diptych.h`, `AnvilBus.h`,
  `PitcherDsp.h`, `KiloheartsDsp.h`, and the large engines (`LovePhilter`, `FruityDelayBank`,
  `FruityMultiband`, `ChorusFx`, `MultibandDelayFx`, `Kepler`, `Slayer`, `Harmless`, `Harmor`,
  `Morphine`, `SytrusEngine`, `LynxDrums`, `FlangusFastDist`, `physmod/LynxModel`).

## lynx-engine

Ported and tested (`cargo test -p lynx-engine`: 138 tests, all green):

- `core/OverloadGuard.h` + `OverloadGuard.cpp` -> `overload_guard.rs`
- `core/StretchDefer.h` + `StretchDefer.cpp` -> `stretch_defer.rs`
- `core/AudioCapture.h` -> `audio_capture.rs`
- `core/WarpEngines.h` + `WarpEngines.cpp` -> `warp_engines.rs` + `fft.rs`
- `core/WorkerPool.h` + `WorkerPool.cpp` -> `worker_pool.rs`
- `core/LiveEventQueue.h` -> `live_event_queue.rs`
- `core/AudioEdit.h` + `AudioEdit.cpp` -> `audio_edit.rs`
- `core/AudioEditTools.h` + `AudioEditTools.cpp` -> `audio_edit_tools.rs`
- `third_party/signalsmith/signalsmith-stretch.h` (the stretch core) -> `time_stretch.rs`: the semantic port
  (`configure`, `process`, `exact`, latencies, `outputSeek*`, transposition with the tonality limit, formant
  factor/compensation, presets) on the port's own FFT. `audio_edit.rs` now uses it; the WSOLA fallback is gone
  (the C++ has no WSOLA path).
- `core/AudioToMidi.h` + `AudioToMidi.cpp` -> `audio_to_midi.rs` (window stitching, model-rate resampling, Basic
  Pitch note creation, melody decoder, options, pitch bends, drum detector, and the Song-writing half `clipFrames`,
  `canPlayNotes`, `addPattern`, `addClipPattern` on lynx-core's real `Song`/`Pattern`/`ChannelDef`/`Clip`).
- `core/TimeStretch.h` + `TimeStretch.cpp` (LYNX's wrapper) -> the second half of `time_stretch.rs`: presets,
  attack splicing, Beats (Classic and Measured laws), Texture and Complex Pro, warp maps and their helpers,
  `timeStretch` / `timeStretchMapped` / `timeStretchSpan`, option keys, cancellation, `VoicePitchShifter` and
  `ShifterStock`/`shifterstock` (pool + registry).
  Boundary: `SamplerSettings`, `WarpModeSettings`, `WarpPoint` and `StretchMethod` are lynx-core's real types now;
  only `SampleData` stays a local documented view (it lives in `core/Instruments.h`, which lynx-core does not have).
- `core/Scheduler.h` + `Scheduler.cpp` -> `scheduler.rs`: re-exported from `lynx-core`'s `song::scheduler` (the whole
  Scheduler port lives there), keeping the engine's `NoteEventType` name; no second copy.
- `core/Instruments.h` + `Instruments.cpp`, the standalone slice -> `instruments.rs`: the global rendering switches,
  the per-thread host block offset / latency shift, and the sampler's gain law.
- `core/RackRenderer.h` + `RackRenderer.cpp`, in slices -> `rack_render.rs`: `MixerMatrix`, the level / pan /
  separation law (`mixerMatrix`, with the triangular law and channel swap) and the per-sample glide across a block
  (`applyMatrix`); `LiveLevels` (the dragged fader / knob atomics); `panGains`, the wrapper's `flWrapperGains`,
  `peakOf`, `squaresOf`, `productsOf`, `finiteBlock`, `anyAbove`; `RackState::slotsOfTarget`; and the buffer
  allocation (`Buffers`, its clamping and index arithmetic for channels, tracks, pieces and send taps); and FL's
  automation timing (`flAutomationTicksOf`, `flTickOf`, the exact running-sum `FlTickClock`); and the container
  reuse test (`sameBranches` / `sameSlotSetup` / `sameContainer`); and the song-analysis helpers
  (`clipShiftWanted`, `notesByChannel`, the instance matching `matchByInstance`); the VCA chains
  (`vcasOf`, `vcaGain`, `vcaMuted`, `applyVcas`); FL's automation change ranges (`flChangePlan`); and the mixer graph
  (`buildMixerGraph`: routing order, inputs, send taps, pre-fader taps, slot connections, layers and the thread split,
  with `currentTrack` and the Patcher hardware-I/O test); and the task graph (`buildTaskGraph`: channel/insert tasks,
  edges from routes, sends and side-chains, roots, and serial-chain fusion); and the FL cut timing
  (`flTickOfPiece`, `samplesToFlTickAt`, `flCutStartsAt`, `flInRange`, `samplesToFlCut`); and the touched /
  released automation slots (`SlotOverrides`: the override bitsets, value clearing and the play-start release rule).
  Boundary: the C++ pan kernel runs in x87 extended precision; this port uses `f64`. The rest of `RackRenderer` (unit
  graph, processing order, split / partition, freeze / bounce, the process loop) is still remaining.
- `core/RenderAhead.h` + `RenderAhead.cpp`, the `RackRenderer`-independent half -> `render_ahead.rs`: the app-wide
  option, the live-target seqlock (`Targets`), `TransportModel` and `planSubBlock` (through MarkerPlan), the
  `Stats` counters, the split CPU meter (`SplitLoad` / `SplitLoadReader`) and the probe's verdict. The
  `RenderAhead` class itself (ring, thread, partition, snapshot hand-off) is built on `RackRenderer`.
- `core/ClipLauncher.h` + `ClipLauncher.cpp` -> `clip_launcher.rs`: the model half (slots and scenes, stop buttons,
  follow groups / targets, launch-quantisation lengths, recorded passes, the slot index) and the live half
  (`Runtime`, the `Player` launch / follow / record state machine, `playBlock`, `schedulePasses`, `resumeAudio`),
  through the Scheduler.
- `core/Comping.h` + `Comping.cpp` -> `comping.rs`, on lynx-core's real `Song`/`Clip`/`PlaylistTrack` (the two
  `noteedit::insertTrack`/`removeTrack` operations it calls are implemented locally, documented, until NoteEdit lands).
- `core/Performance.h` + `Performance.cpp` -> `performance.rs` (zone clips, the command queue, the Player's launch /
  motion / sync state machine, the MIDI mapping, recorded passes / clips, `schedulePerformance` through the Scheduler,
  and `prepareForPerformance` through NoteEdit / Sections / ChordLane).
- `core/Recorder.h` + `Recorder.cpp` -> `recorder.rs`: take placement (punch ranges / parts, the Song-mode origin,
  clip growth), note and automation commits, automation write modes / thinning / Touch glide, the MPE `NoteRecorder`
  (curves, preview, song origin and reach), count-in catching and live clock timing, and Capture MIDI.
  Boundaries: `scorelog::Entry` (`ScoreEntry`) and `layoutstyle::Style` (`LayoutStyle`) are documented views until
  those core modules land; the `PlaylistOps.cpp` lane helpers are ported locally.
- `core/TakeRecording.h` + `TakeRecording.cpp` -> `take_recording.rs`: the device-free half (latency compensation and
  setup keys, sample-accurate take placement / punch parts / loop passes, the latency ping, the crash-safe WAV writer
  with repair and read-back, the journal and take names), `TakeStream` (the audio/writer-thread ring with counted
  gaps), and the Song-facing half (`takeTrack`, `linkTakeTrack`, `playbackInsert`, `armedRecordsNothing`,
  `placeTakeClips`, `compTrackOf`, `promoteTake`) on lynx-core's real model. `PdcPlan` is a documented boundary (only
  its per-track input alignment is read); `autolink::pairedTakeTrack` is ported locally.

Parity note (measured): on a 440 Hz sine stretched 1.5x with the general preset, the strongest bin of the port's
output is 440.0 Hz (0.0 cents off) at the test's 0.5 Hz DFT resolution; the C++ tests allow 3-6 Hz. The port's
stretch is a semantic port of the Signalsmith core, not its SIMD/template implementation.

### Remaining

- The `Song`-facing carriers of `copySpanInfo` beyond the local `SampleData` view.
- `RenderAhead.cpp`'s `RenderAhead` class, the rest of `RackRenderer.cpp` and the instrument engines of `Instruments.cpp`.
- `src/engine` device/plugin/bridge code - JUCE / OS facing.

## lynx-dsp (round 3)

`cargo test -p lynx-dsp` is green (143 tests).

- **ported / tested this round**: `corrode.rs` (`Corrode.h`): the knob laws, the measured depth
  laws, the legacy Erosion mappings, the closed-form biquad noise gain and the `Engine` (modulated
  1 ms delay line, band-passed noise, stereo blend, 4-point Lagrange read).
- **remaining**: the rest of `MixSuite.{h,cpp}` and `Effects.{h,cpp}`, `SpaceVerb.h`,
  `EmphasisEngine.{h,cpp}`, `MinPhaseBand.h`, `EmberTape.h`, `Soundboard.h`, `Platter.h`,
  `Timeprism.h`, `Harmonia.h`, `Diptych.h`, `AnvilBus.h`, `PitcherDsp.h`, `KiloheartsDsp.h`, and
  the large engines (`LovePhilter`, `ChorusFx`, `MultibandDelayFx`, `FruityDelayBank`,
  `FruityMultiband`, `LynxDrums`, `Kepler`, `Slayer`, `Harmless`, `Harmor`, `Morphine`,
  `SytrusEngine`, `FlangusFastDist`, `physmod/LynxModel`).

## lynx-dsp (round 4: effect infrastructure)

`cargo test -p lynx-dsp` is green (149 tests).

- **ported / tested this round**:
  - `effects.rs`: the boundary views for the Song-owned types the DSP reads -
    `SlotConnections` (routed, main/side source, 8 output pairs), `LiveInput` (the audio
    thread's input channel views) and `HardwareOutput` (per-channel buses, `bus()`,
    `drain_into()`, the active flag and the cue gain), plus the existing `Effect` trait,
    `EffectParams`, `NoteMask` and `EffectInfo`.
  - `mixsuite.rs`: the shared foundations of `MixSuite.{h,cpp}` - `db_to_gain` / `gain_to_db` /
    `log_map` / `lin` / `on` / `coef`, `biquad_mag`, `OnePoleHp`, `Delay2<N>` and the `Meters`
    (gain-reduction / input / output, `peak`, `set`, `set_detector`) - with the `Oversampler`
    already in `oversampler.rs`.
- **remaining**: the five strip effects of `MixSuite.cpp` (Ridge Strip, Glow Leveler, Hush,
  Aether, Ember) and their engine dependencies (`DynamicsSuite`, `EmberClassic`, `EmberTape`,
  `ParametricEqLinear`, `VoiceMatch`, `VoxStrip`, `AnvilBus`, `Soundboard`, `Platter`,
  `Timeprism`, `Harmonia`, `Diptych`), the rest of `Effects.{h,cpp}` (the `EffectKind` /
  `EffectSlot` factory paths of `Song.h`), and `ChorusFx`.

## lynx-dsp (round 5: dependency engines)

`cargo test -p lynx-dsp` is green (181 tests).

- **ported / tested this round**:
  - `ember_classic.rs` (+ `ember_classic_tables.rs`) (`EmberClassic.{h,cpp}`): the five style
    models, their Punish and high-drive tables (round trial187b and 190ar), the control laws,
    the x4 half-band oversampler, the pre / de-emphasis shelves, the measured 31-tap High cut
    grid, the bias-following asymmetric curve, the servo coupling and the dry-path gain table.
  - `ember_tape.rs` (`EmberTape.h`): the `Model` constants, the exact and tabulated Langevin
    function, the Jiles-Atherton `Hysteresis` loop with its relax/creep, the fast `tanh`, the
    first-order sections, the RBJ `Peak` and `small_signal_gain`.
  - `vox_strip.rs` (`VoxStrip.{h,cpp}`): every control law and inverse, the 24 processing
    orders, the notch / high-band Q tables, the magnitude-matched peaking design, the
    de-esser / de-ploser detectors and splits, the EQ and the compander (expander,
    compressor, make-up, drive), with the look-ahead delays and the meters.
  - `platter.rs` (`Platter.h`): the record-wear engine - knob laws, tracing band and pinch
    resonator, rectified tracing term, folded pinch curve, seeded crackle and its tail, and
    the Drive-0 bit-exact pass-through.
  - `harmonia.rs` (`Harmonia.h`): the spectral resonator engine - every knob and measured law,
    the 2048-point Hann analysis on `spectral_core`, the 256-partial oscillator bank with its
    target / amplitude ramps, the four modulation modes, unison copies, excitation band
    energy, the limiter and the equal-power dry / wet.
  - `timeprism.rs` (`Timeprism.h`): the spectral freezer and delay - the resolution frames,
    the up-to-eight freezes with their fades and hold, onset / interval / manual triggering,
    the per-bin delay times (Time, Tilt, Spray, Mask, Stereo), the feedback ring with its
    frequency shift, the dry / wet crossfade and the fixed reported latency.
  - `soundboard.rs` (`Soundboard.h`): the resonant body - the seven objects' mode ratios,
    Tune / Decay / Material / Brightness / Inharmonics laws, Hit / Listening shapes, the
    complex mode bank, Width, the input filter, bleed and the soft 0 dBFS limit, with the
    5 ms structural fade.
  - `diptych.rs` (`Diptych.h`): the stereo dimension chorus - the seven mode specs, every
    knob law, the `Compander`, the two BBD lines (pre / de-emphasis, anti-alias and
    reconstruction sections, ADAA charge limit with its half-band 2x path, Hermite read,
    clock-dependent loss, seeded noise), the opposite triangle sweep, the cross-mix matrix,
    the limiter, meters, `hold_lfo`, the tail length, the idle sleep and the denormal flush.
- **remaining**: the five strip effects of `MixSuite.cpp` (Ridge Strip, Glow Leveler, Hush,
  Aether, Ember) and the engines they still need (`DynamicsSuite`, `ParametricEqLinear` with
  its `ParametricEqFl` base, `VoiceMatch`, `AnvilBus` with `FacetEq`), the rest of
  `Effects.{h,cpp}`, `ChorusFx`, and the other engines not yet ported (`LovePhilter`,
  `FruityDelayBank`, `FruityMultiband`, `MultibandDelayFx`, `Kepler`, `Slayer`, `Harmless`,
  `Harmor`, `Morphine`, `SytrusEngine`, `LynxDrums`, `FlangusFastDist`, `physmod/LynxModel`,
  `SpaceVerb`, `EmphasisEngine`, `MinPhaseBand`, `PitcherDsp`, `KiloheartsDsp`).

## lynx-dsp (round 6: minimum-phase band and pitcher)

`cargo test -p lynx-dsp` is green (186 tests at the time of writing; the crate is shared with
other porting agents, so the total moves).

- **ported / tested this round**: `minphase.rs` (`MinPhaseBand.h`, round 147/150/152/190px) - the
  measured Dynamic-phase band design of Prism Multiband: `warp`, the crossover share / magnitude
  helpers, the five slope shapes (`dynamicSideCode`), the measured 6 dB/oct side model
  (`sixParams` with `ProMbSixDb.inc`), the narrow-band adjustment (`ProMbNarrow.inc`), the
  `SixDbModel` (Butterworth and quadratic root sets, bell and mixed-order sides), `bandMagnitudeM`,
  and the `Band` engine - the minimum-phase spectral factorisation (stable quadratic roots of the
  middle band, Butterworth zero sets for the edge bands, Aberth's method for mixed orders), the
  kept-pole design cache, bilinear sections, the exact DC gain and F = S², plus `response` and
  `process`. The data tables are generated mechanically from the C++ `.inc` files
  (`minphase_tables.rs`). Tests from `Parity147Tests.inc` (magnitude and phase at 1 kHz for six
  bands, the designed magnitude matching the linear-phase law at six frequencies, stability) and
  `Perf190pxTests.inc` (a gain sweep on kept poles is bit-identical to a fresh band, response and
  samples).
  - `pitcher.rs` (`PitcherDsp.h`): FL Pitcher's header-only DSP - the `Params` (raw FL values), the
    AMDF pitch detector (tracker high-pass, 16 double one-poles, frame normalisation, first local
    minimum under 0.3, range / 1000 Hz validity), the 128-note correction mask with key bypass and
    the Correction Speed pole, the plain shifter (4 Hermite heads, period splices, 128-sample
    cross-fade), the TD-PSOLA formant shifter (2-period Hann grains, gender resampling, 256-Hann
    overlap-add pass-through), Harmonize / MIDI held notes, `noteOn` / `noteOff`, the read-outs
    (`inputClass` / `outputClass`) and the reported latency (9 / 257). Tests: the window and
    latency, 440 Hz sine detection (pitch class 9, corrected to itself) plus block determinism,
    and the formant path's 257-sample latency.
- **remaining**: the five strip effects of `MixSuite.cpp` and the engines they still need
  (`DynamicsSuite`, `ParametricEqLinear` with its `ParametricEqFl` base, `VoiceMatch`, `AnvilBus`
  with `FacetEq`), the rest of `Effects.{h,cpp}`, `ChorusFx`, and the other engines above
  (`PitcherDsp` is now done).

## lynx-dsp (round 7: Fruity Multiband)

`cargo test -p lynx-dsp` is green.

- **ported / tested this round**: `fruity_multiband.rs` (`FruityMultiband.{h,cpp}`): FL's 28
  controls (min / max / defaults), `State` and its `parse`, `normalised` / `raw`, `toParams`,
  the parameter names and FL-unit texts, the complete engine - FL's float sine / cosine (its
  runtime FMA polynomials), its float power (`ln` / `exp2` tables, fused correction steps), the
  105-tap Kaiser FIR design (ideal low/high/band pieces, ramp segments, window), the 4th-order
  Butterworth IIR crossovers, the held-peak detector with its knee curve and smoothing, the
  three bands (crossover, compressor, make-up, meters), the output sum with per-band enable and
  master gain, and the soft limiter - plus the `Effect` wrapper (`prepare`, per-block controls,
  linear-phase latency, band meters, `controlOutput`). Tests from `tests.cpp`: the three FL DLL
  golden renders (IIR / linear-phase / hard-compression, 2e-6 tolerance) and the parameter round
  trip with the exact-control state.
- **remaining**: the five strip effects of `MixSuite.cpp` and the engines they still need
  (`DynamicsSuite`, `ParametricEqLinear` with its `ParametricEqFl` base, `VoiceMatch`, `AnvilBus`
  with `FacetEq`), the rest of `Effects.{h,cpp}`, `ChorusFx`, and the other engines above
  (`FruityMultiband` is now done).

## lynx-dsp (round 8: Glow Leveler and its opto engine)

`cargo test -p lynx-dsp` is green.

- **ported / tested this round**:
  - `voicematch.rs` (`VoiceMatch.h` / `VoiceMatch.cpp`, the `opto` namespace): the electro-optical
    cell of the "Opto classic" voicing - `Settings`, every measured law (gain / peak reduction / Hi
    Freq tables, AUTO MAKEUP, sensitivity, the idle response), round 123's cell and the measured
    round-165w release / attack law, the round-190dm exposure memory, the round-190fx even
    side-chain weighting, and the round-190lf compact cell law (`processCell`) with its fitted
    constants. `Leveler` runs the fast / slow conductances, the tilt filter, the saturating
    harmonics and the idle filter. Tests: the table laws and their inverses, and a tone that is
    reduced then recovers.
  - `glow.rs` (the Glow Leveler section of `MixSuite.{h,cpp}`): the `Param` indices, `gainDb` /
    `sidechainDb` / `trimDb` / `analogHz` / `vuModeOf`, `classic`, the Auto-makeup linked edit, the
    complete `Leveler` effect - its own engine (feedback peak cell, fast + slow conductance with
    memory, auto make-up, ANALOG pink noise + mains hum) and the classic path through
    `vmatch::opto`, with dry / wet, Trim, meters and the measured parameter texts. Tests: the
    analog / VU laws and the linked edit, the compress / limit slopes, and the classic voicing.
- **remaining**: the other four strip effects of `MixSuite.cpp` and the engines they still need
  (`DynamicsSuite`, `ParametricEqLinear` with its `ParametricEqFl` base, the rest of
  `VoiceMatch`, `AnvilBus` with `FacetEq`), the rest of `Effects.{h,cpp}`, `ChorusFx`, and the
  other engines above (`Glow Leveler` is now done).

## lynx-dsp (round 9: Aether and the Vitamin enhancer)

`cargo test -p lynx-dsp` is green.

- **ported / tested this round**:
  - `vitamin_law.rs` (`VitaminLaw.h`, round 190mm): the `Fit` constants and `Settings` of the
    five-band harmonic enhancer, the in-phase squared-biquad crossovers with their compensation
    all-pass tree, the direct path and the per-band soft-saturated enhancement. Test: the five
    bands sum back to an all-pass of the input.
  - `aether.rs` (the Aether section of `MixSuite.{h,cpp}`): the `Param` indices, the air /
    exciter / Vitamin parameter laws and their inverses, the round-124 dynamic air model
    (`dyn::Engine`: the measured mid / high band grids, two 4:1 stages with hold, feedback and
    two-pole gain smoothing) and the complete `Air` effect - the 4x oversampled shelf + exciter
    path, the dynamic path, the five-band Vitamin path, dry / wet, Output, meters and latency.
    Tests from `MixSuiteTests96.inc`: the neutral setting is a pure delay of the reported
    latency, the air shelf measures +10 dB at 10 kHz and flat at 200 Hz, and the exciter makes a
    2nd harmonic on a 5 kHz tone (none on a 300 Hz tone) while Character gives odd harmonics.
- **remaining**: the other three strip effects of `MixSuite.cpp` (Ridge, Hush, Ember) and the
  engines they still need (`DynamicsSuite`, `ParametricEqLinear` with its `ParametricEqFl` base,
  the rest of `VoiceMatch`, `AnvilBus` with `FacetEq`), the rest of `Effects.{h,cpp}`, `ChorusFx`,
  and the other engines above (`Aether` is now done).

## lynx-dsp (round 10: Hush and its de-esser engines)

`cargo test -p lynx-dsp` is green.

- **ported / tested this round**:
  - `voicematch.rs` (the `deesser` and `vocalds` namespaces of `VoiceMatch.{h,cpp}`): the classic
    split-band de-esser (its measured constants, band-pass / listen paths and reduction), and the
    single-vocal de-esser (4th-order band and body filters, the "stands out" test, the gate, the
    reference's Stereo Link / Mid-only / Side lanes, the round-190iq timing and round-190js
    revision laws, its look-ahead ring). Tests: the laws and both engines on tone bursts.
  - `hush.rs` (the Hush De-esser section of `MixSuite.{h,cpp}`): the `Param` indices, every range
    law (old and extended Input / Output, 2 … 20 kHz high-pass, pan), the `ProLink` detector and
    delta lanes, the balance, and the complete `DeEsser` effect - Hush's own split / wideband
    engine with the look-ahead delay, Linkwitz-Riley band split, oversampled band / gain paths,
    the measured Classic and Vocal voicings via `vmatch`, the Renaissance law via
    `ren_dynamics`, input / output pan, Air + Mix with the latency-compensated dry line, and the
    meters. Tests: the law ranges and inverses, sibilance reduction on a 300 Hz + 7 kHz signal,
    and the classic / vocal voicings running finite.
- **remaining**: the other two strip effects (Ridge, Ember) and the engines they still need
  (`DynamicsSuite`, `ParametricEqLinear` with its `ParametricEqFl` base, the rest of
  `VoiceMatch`, `AnvilBus` with `FacetEq`), the rest of `Effects.{h,cpp}`, `ChorusFx`, and the
  other engines above (`Hush` is now done).

## lynx-dsp (round 11: SpaceVerb)

`cargo test -p lynx-dsp` is green.

- **ported / tested this round**: `space_verb.rs` (`SpaceVerb.h`): LuxeVerb's Space engine in
  full - `Style` / `Settings` / `bandDecay`, the 16-line FDN with its Hadamard mixing, per-line
  Jot absorption shelves and modulation, input all-pass diffusion, the tapped early-reflection
  stage, the equal-power dry / wet and ducking (revision 0), plus revision 1's true-stereo split
  into two 8-line networks with the width matrix / rotation, the 2-line and early networks, the
  fitted tap laws and measured fixed early taps, its output filter bank and thickness law. The
  delay lines use the C++'s 4-point Hermite read. Tests: `bandDecay`'s style / multiplier laws,
  an impulse response that is finite and decays, and determinism plus revision-dependent output.
- **remaining**: the two strip effects (Ridge, Ember) and the engines they still need
  (`DynamicsSuite`, `ParametricEqLinear` with its `ParametricEqFl` base, the rest of
  `VoiceMatch`, `AnvilBus` with `FacetEq`), the rest of `Effects.{h,cpp}`, `ChorusFx`, and the
  other engines above (`SpaceVerb` is now done).

## lynx-platform

Area: `src/ui`, `src/platform`, `src/plugin`, `src/bridge` and the pure-logic helpers they use.
`cargo test -p lynx-platform` is green with 586 tests.

- **ported**:
  - UI/i18n/menus: `i18n` (`ui/I18n.cpp`; tables embedded from `resources/i18n`), `i18n_locale`, `keytext`,
    `menu_custom` (`core/MenuCustom.h`), `menu_custom_ui` (the JUCE-free helpers of `ui/MenuCustomUi.cpp`),
    `menu_mnemonic`, `action_search` (`core/ActionSearch.h`), `action_search_ui` (the palette rows, English
    paths, recent list and footer parts of `ui/ActionSearch.cpp`), `font_preview`, `search_query`,
    `theme_palette` (`core/ThemePalette.cpp` in full: palette, contrast, buttons, menus, adjustments, dots,
    tracks, lit steps), `theme_settings` (the `.lynxtheme` JSON), `theme_look` (the pure colour / menu /
    clip-look helpers of `ui/Theme.h`), `theme_text` (the text-measuring rules of `ui/Theme.cpp`),
    `text_size`, `type_ahead`.
  - Music/editing/maths: `modal_helper` (`core/ModalHelper.h` in full: scales, spelling, signatures,
    chords, key analysis, related keys, borrowed chords, voicing, favourites), `piano_roll_tools` (chord
    progression parsing / naming / detection from `core/PianoRollTools.cpp`), `keys` (the chord part of
    `core/KeyMap`), `shortcut_manager` (the KeyPress mapping and shortcut set of `ui/ShortcutManager.cpp`),
    `tempo_tapper` (the remembered switch and mute beats of `ui/TempoTapper.cpp`), `modmap`, `ruler_gestures`,
    `value_math`, `stacked_lanes`.
  - Sync/bridge/platform: `midi_sync` (`core/MidiSync.cpp`), `pearch`, `plugin_catalog` (`combinedBits`),
    `plugin_host` (the entry metadata and the minimal `AudioProcessorHost` trait for
    `Vst3Entry` / `Lv2Entry` / `ClapEntry` / `LinkAnchor`), `desktop_entries` (`core/DesktopEntries.h`),
    `store_package` (`core/StorePackage.h`), `os_paste` (`core/OsPaste.h` + the text fallback of
    `platform/OsClipboardFiles.cpp`), `crash_guard` (the report text helpers of
    `platform/CrashGuard.cpp`), `file_types` (the pure desktop-entry text of `platform/FileTypes.cpp`),
    `paths` (settings / documents / caches / plugin folders / case-insensitive resolution / ffmpeg /
    own temp folder from `platform/Paths.cpp`), `platform_sys` (statx birth time on Linux, main-thread
    stack limit), `loop_info` (the Browser row text and tempo/key text of `ui/LoopInfo.cpp` /
    `core/LoopAnalysis.cpp`, with the result cache and its text form), `native_embed` (the CLAP window
    API, the editor-scaling marks, a real X11 child window through a run-time libX11 shim, and the
    `cfg(windows)` / `cfg(macos)` HWND / NSView and DPI-walk branches of `platform/NativeEmbed.cpp`),
    `realtime` (the status text and one-time hint, plus real Linux promotion through sched /
    RLIMIT_RTPRIO and `dbus-send` for RealtimeKit / the portal of `platform/LinuxRealtime.cpp`),
    `child_hygiene` (the start descriptor set, close-on-exec and the real waitpid status rescue of
    `platform/ChildHygiene.cpp`), `clipboard` (CF_HDROP decoding, the system-file paste choice and the
    Linux / macOS / Windows clipboard readers through `wl-paste` / `xclip` / `xsel` / `pbpaste` /
    PowerShell of `platform/OsClipboardFiles.cpp`), `package` (the simulated package identity, the
    `--packageinfo` report, and the `cfg(windows)` package identity / ShellExecute relaunch of
    `platform/Package.cpp`), `crash_handler` (the Unix signal handlers with a report writer and hang
    watchdog, and the `cfg(windows)` unhandled-exception filter with a dbghelp minidump),
    `export_catalog` (`plugin/ExportCatalog.h`, parsed from `plugin/plugins.def` into
    `lynx-core`'s `EffectKind` / `InstrumentKind`), `export_processor` (the portable processor logic
    of `plugin/ExportProcessor.cpp`: parameters, bus layouts, state matching, the side-chain track and
    a new plugin's Song), `audio_host` (the generic `AudioProcessorHost` adapter: parameter layout,
    prepare / release, audio / MIDI / side-chain routing, state save / load and bus layouts, with a
    fake host), `link_anchor` (`plugin/LinkAnchor.cpp`'s link object: factory identity, process-wide
    creation and lookup), `lynx_banks` (`core/LynxBanks.cpp`'s registry, preset paths and the
    with-preset / default-channel rules against `ChannelDef`), and `bridge` (the x87 control word,
    command-line tokenizing, `--scan-one`, and the plugin-host / scan state machine of
    `bridge/Bridge32Main.cpp`), and the UI helpers of this round: `shot_scale` (`core/ShotScale.h` +
    the argument / suffix rules of `ui/ShotScale.h`), `text_cache` (TextCache's keys, hashing and eviction),
    `window_places` (the place registry, keys and stored form of `ui/WindowPlaces.h`), `wide_meter_paint`
    (`widemeter`'s scale / peak text and `ui/WideMeterPaint.h`'s layout and meter bands),
    `drag_song_watch`, `history_panel`, `inline_type_in`, `delete_fade`, `cross_clipboard` (the
    envelope and side-channel rules of `engine/CrossClipboard.cpp`), `midi_clipboard`, `mod_ring`,
    `simple_look`, `picker_look`, `live_clip_look`, `sample_analysis` (the pure helpers of
    `core/SampleAnalysis.cpp`: recent listings, XDG downloads, links, Internet Archive, file names,
    audio signatures), `audio_clipboard`, `window_clipboard`, `recent_downloads`, `fruity_dance`
    (`core/FruityDance.h`'s sheet names / layout / keys and `SheetAnimator`), `gamepad_map`
    (`core/GamepadMap.h` in full), `gamepad_input` (the poller's slot / search state), `key_focus`,
    `playlist_range` (the range geometry, hit testing, drag move, keys and menu data of
    `ui/PlaylistRange190pa.inc` against `TrackRange` / `rangeedit`), `playlist_points` (the pen
    modifier, clip-time mapping, band selection and group move of `ui/PlaylistPoints190lw.inc` against
    `AutoPointEdit`) and `quick_pick` (QuickPick's built-in keys, Plugin database entries, effect keys
    and first-character picking), `track_inserts` (`core/TrackInserts.h` in full), `playlist_view`
    (Playlist track heights from `core/EditorPolish.h`, track / tick mapping, lane rows and bodies,
    clip rectangles and edge hit testing, sample-drop targets), `mixer_layout` (`core/MixerLayout.h`
    in full), `strip_inserts` (`core/StripInserts.h` in full), `paint_ab` (the paint switches),
    `image_caches` (the image-cache registry) and `picture_check` (a picture's statistics, difference
    and the cached-picture verdict); `loop_info` now also has the worker's request filter and the
    cache's line save / load.
    The next UI round added: `pattern_blocks_view` (the Pattern Blocks section's rows, hit testing and the
    pencil / brush / eraser / mute / select / slice / zoom / listen / slip gesture state machine against
    `lynx-core`'s `patternblocks`, with FL 10's destructive pattern slice), `event_editor` (the event
    editor's grid, time / value geometry, snapping, cell / line / scale / LFO gestures, one-step gesture
    commit and automation conversion against `eventedit`), `chord_lane` (the Chord lane's blocks, hit
    testing, move / resize drag and bar-range placement against `chordlane`), `quick_add_palette` (the
    palette's entry lists, search-language filter, recents, selection and key navigation), `start_from_panel`
    (its entries, card geometry, row text, selection, keys and background preview state), `track_icons`
    (`core/TrackIcons.h`'s icon catalog and FL-index mapping plus the picker's word search and navigation),
    `plugin_header` (the fixed header slot grid, the narrow preset bar, hit parts and the per-slot snapshot
    undo / redo), `colour_picker` (HSV / ARGB, the wheel and strip mapping, slider / hex fields and the
    colour menu's items), `sample_properties` (the 128-key range keyboard's geometry and FL's 15-digit
    number text) and `groove_pool` (the Groove Pool's rows, value columns, scroll, drag law and clamped
    edits against `lynx-core`'s `groove`).
    The UI round after that added: `dialog_frame` (LYNX's dialog rules: title row / body geometry, whole-device-pixel
    bands, the highlighted-name sentence, access letters and button row, the window height and the scrolling area of a
    short window), `start_page` (`core/StartPage.h` in full plus the card's layout: recents filter with the Browser's
    query syntax, FL's "ago" / size texts, template order, keys and rows), `versions_panel` (saved versions and backups:
    the entries of a project's family, each row's file, the label files, "how long ago", the status line and the panel's
    geometry; the versions model is kept here because this crate only sees `lynx-core`), `map_mode` (a mapping target's
    stored form, key / assignment texts, parameter range text and typed range, browser columns, rows and drag),
    `midi_out_editor` (the GM names, a knob's configure form and its per-type ranges, the knob pages, control edits and
    a reset's messages against `lynx-core`'s `midiout`), `analyse_sample` (where a link goes, the saved file's name
    following its signature, tempo / key / length / loudness texts, half / double tempo and the panel size),
    `onboarding` (`core/Onboarding.h` in full: the five choices, start-up action, Next-3 items and their ticking,
    empty-state hints, contextual tips and their gate, the kept state, against a `SimpleTracks` host trait),
    `notices` (the notice cards: id replacement, at most three, stacking, height, hold time, hint copy and the usual
    wordings), `how_to` (the guide card of every main window: its steps, the site URLs in the app's language, the card's
    height and its anchor area) and `reference_match_panel` (the analysis texts, log frequency axis, plot split,
    vertical ranges, grid and clamped tone curves).
    This round's UI sweep added: `value_control` (`ui/ValueControl.{h,cpp}`'s value spec, text / typed
    parsing, percent / pan / fader specs, inverse parser, digit wheel, drag gesture, wheel law and hint),
    `sections_lane` (the Sections lane's block / "+" geometry, hit testing and the move / copy / replace /
    swap drag state machine against `lynx-core`'s `sections`), `hint_bar` (`ui/HintBar.cpp` with
    `core/HintMarkup.h`: markup tokens, plain text, item layout, posted / notice hints and the quick tip's
    size and place), `splash` (the start-up card's easings, drop / impact / glow / ripple / shadow and its
    duration and fade), `mixer_rows_view` (the Mixer rows section's divider, row, meter, M / S, fader and
    drop geometry and its drag laws), `frame_ticker` (`ui/FrameTicker.h` + `core/FramePacing.h`: even
    divisors, pacer / divider, frame-rate read-out and time-based falloff), `wrapper_menu` (FL's plugin
    wrapper menu structure, every item in FL's order, greyed or ticked), `clip_properties` (the Clip
    properties window: locating the clip after a sort, its height, the form as `clipprops::Props` and the
    group edits), `window_audio` (the cross-window audio-device link: holder, bar text, received verbs and
    reopen rules) and `lyrics_panel` (`core/Lyrics.h` in full plus `ui/LyricsPanel.cpp`'s editor helpers:
    positions / headings, jumps, the playing line, stamped edits, search, export and word count), and
    `workspace` (`core/Workspace.h` in full: the panel ids and enum, default layout, docked-Browser free
    area, stacking / focus / toggle, maximised areas, panel placement and clamping, resize scaling,
    Playlist re-docking, off-screen bring-back, the versioned text form with its repair rules, and edge
    snapping), and `tools_guide` (`core/ToolsGuide.h` in full: the hand-written rows, layout bits,
    tour stops, saved state, target parsing and the row search, over `tools_guide_catalog`'s
    `core/ToolsGuideCatalog.h` data), and `note_curves` (`core/NoteCurves.h` in full: the pitch /
    timbre / pressure lanes, value lookup, normalise, slice / scale / RDP thinning and the editing
    helpers, with the value-semantic `NoteCurvesRef` handle), and `rack_filter` (`core/RackFilter.h`
    in full: FL's built-in All / Audio clips / Unsorted views, the group shown test, keeping a
    selection inside a filter, the shown group names and filter clamping), and `undo_names` (`core/UndoNames.h` in full: every undo action, FL 2026's and Live 12's English names and LYNX's own, and the per-layout menu / History row forms).
- **deduplicated**: `preferences` is not implemented here. `lynx-core` ports `core/Preferences.cpp`, and this
  crate depends on `lynx-core` and re-exports it as `lynx_platform::preferences`. `notenames`
  (`core/NoteNames.h`) and `timecode` (`core/Timecode.h`) also live in `lynx-core`; `midi_sync` keeps its MTC
  quarter-frame / full-frame helpers because they are part of `MidiSync.cpp`, not `Timecode.h`.
- **tested**: 586 unit tests from Sel168t, KeyText190uv, Issues190nq, Research190on, MidiSync165, Menus190tr,
  Bridge176a, Round190us, Theme162, Typeahead170b, Feat132, Rea153, G1menus190je, Polish190jp, Issues190qj,
  Modal190mc, ChordKey190ty, Store165, Issues274_190qr, UxTracks190tp, LoopAnalysis190kx, ShotScale190bi,
  Dance190ba, Gamepad184a, AnalyseSample190vj, PlaylistView190so, Mixer168h, Rackmix190io, FirstRun167v,
  Issues171a, Issues190jz, Bugs190nq, ToolsGuide190vg, Mpe190hy, Q1c190rz, Issues190oq, Details2_190td, Presets190tn, Tempo190tv, SlotCopy190ua and the locale checks of tests.cpp, plus
  edge cases (chord parser, search query language, mnemonic marks, text sizes, type-ahead, theme maths, JSON
  escapes, path case matching, desktop-entry quoting, key-press mapping, clip looks, voicing, favourites).
- **remaining**:
  - `src/ui`: 159 of its 426 files (19 % of their lines) are covered; the rest remain. Many are JUCE widgets or need the engine's live `Song` /
    `AudioEngine`; QuickPick's menus (`AudioEngine` / `GeneratorCatalog` / `PluginHost`), the LoopInfo
    analysis worker (audio detection), the Playlist's JUCE mouse handling around the now-ported range /
    point state, the cached drawing helpers of `Theme.cpp` that need a `juce::Graphics`, and the Chord
    helper panel's widget layer (`ModalHelper` itself is done) remain. This round ported every
    standalone pure-logic piece found in the batch above.
  - `src/platform`: the remaining pieces are the toolkit glue and the parts only another OS can build. The
    X11 embed needs JUCE's live display and X lock (it is created in `NativeEmbed` but cannot be tested
    without a display); the clipboard prefers command-line tools where a host has no native binding;
    the exported `waitpid` symbol needs a linker shim (the rescue itself is `waitpid_rescuing`);
    realtime uses `dbus-send` rather than binding libdbus; and the Windows / macOS branches of
    `NativeEmbed`, `Package`, `relaunchFromAsciiPath` and the crash filter are `cfg`-gated and are not
    built on this Linux host (their unsafe OS calls are documented at each site). JUCE's own crash
    handler and the app's hang-watch timer still own the process-level wiring; `crash_handler` has
    the report format, signal handlers, watchdog and Windows minidump branch.
  - `src/plugin`: `plugin_host` ports the entries' shared identity, format flags and the
    `makeProcessorAt` dispatch behind `AudioProcessorHost`; `export_catalog`, `export_processor`,
    `audio_host` and `link_anchor` cover the catalog, the portable processor logic, the generic host
    adapter and the link object. What remains is the JUCE `AudioProcessor` implementation itself (the
    audio callback into the engine, the editor, host parameter gestures) and the bank factories:
    `core/*Bank.cpp` and `LynxBanks.h`'s `Preset::apply` write engine parameter tables
    (`ModelParams` / `SynthParams`) that live with the engines, not in `lynx-platform`; `lynx_banks`
    keeps the registry and takes any factory at run time.
  - `src/bridge`: `Bridge32Main.cpp`'s JUCE / Windows application entry (window, plugin formats,
    process termination) remains; its portable helpers (`PeArch`, `PluginCatalog::combinedBits`, the
    x87 control word, command-line parsing and the state machine) are ported.
  - `ControlSurface`, `RemoteMap` and `PluginLayout` live in `src/core` (the `lynx-core` crate) and need its
    `Song` / `PluginHost` model; they are not forked here.
