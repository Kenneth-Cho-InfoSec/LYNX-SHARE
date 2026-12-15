# lynx-engine-host porting notes

Crate for the engine-host C++ sources (`src/engine`, `src/platform`, `src/plugin`, `src/bridge`) that are
not in `lynx-engine` / `lynx-platform`.

## Ported

### Batch 1

- `metronome.rs` — `src/core/MetronomeVoice.h` + `src/engine/Metronome.{h,cpp}`:
  - the five sounds (Hi-hat, Tick, Beep, Cowbell, Pulse), FL's file names, menu order, the legacy
    `metronomeSound` mapping, `clampSound` and `targetTrack`;
  - the synthesised stand-ins for FL's WAV files (same lengths and peaks: 4612 / 657 / 3000 / 9467 / 67
    frames at 44.1 kHz);
  - one click `Voice` (beat / downbeat gains, downbeat two semitones up, linear resampling, a new click
    cuts the old one);
  - `beatAt` / `Span` / `Beat`: the meter's beat grid, a 6/8 bar clicked in eighths, the count-in running
    the first span's grid backwards; tests include `Follow190fgTests.inc`'s
    `follow190fg_metronome_clicks_the_meters_beats` enumeration (added while `cargo test` was blocked by
    dep compile errors, unverified by a run at the time);
  - `Metronome`: `prepare` and `render` (count-in, metronome / only-while-recording switches, the
    Playlist signature table's seqlock version check, the volume law from `lynx_platform::value_math`).
  - Boundaries: the transport atomics are a `TransportState` snapshot; reading FL's WAV files is the
    `SampleLoader` trait (`WavLoader` reads basic PCM / float WAV, `NoLoader` falls back), since the C++
    uses JUCE's `AudioFormatManager`.
- `device_guard.rs` — the portable state of `src/engine/DeviceGuard.{h,cpp}`: the hung-device registry
  (`mark_hung`, `last_hung`, `hung_count`, `is_hung` with its "Try again" consumption, `allow_again`,
  `hung_error`), the timeout setting (`LYNX_DEVICE_OPEN_TIMEOUT_MS`, at least 200 ms, else 10 s), and
  `run_bounded` / `wait_for` (a driver call on a worker with a time limit; the worker keeps its state when
  the caller gives up). The JUCE `AudioIODeviceType` / `AudioIODevice` wrappers, the Windows message pump
  and the signal-mask restore are OS glue and are not bound here.
- `standin_audio_device.rs` — `src/engine/StandInAudioDevice.h`: the stand-in `Device` and `Type` for the
  self-tests (two output channels, `block` samples at `rate` on its own thread, a callback lock, the
  output tap, start / stop with `aboutToStart` / `stopped`, active channels, latency) with the `Callback`
  trait in place of JUCE's `AudioIODeviceCallback`.

### Batch 2

- `midi_sync_io.rs` — `src/engine/MidiSyncIo.{h,cpp}`: MIDI master sync to the configured outputs (MIDI
  clock / MTC generator per output), external clock follow (`Receiver` commands, phase lock with the
  user's offset and the heard latency, ±5 % tempo pull, relocation over half a beat), the smoothed block
  clock from the audio callbacks, the time-stamped sender (`run_step`: due messages, port queues, stop /
  panic markers, note tracking and release), MIDI Out port routing with the echo guard, hardware port
  bits, "Send all notes off" (CC 123 bursts and the port notes), device latency, status text and the
  per-second stats. Boundaries: `MidiOutputDevice` / `MidiDeviceHost` replace JUCE's `MidiOutput`,
  `TransportControl` the Transport atomics, `Queue` the lock-free SPSC queues, and `run_step` is the
  sender thread's loop body (the caller owns the thread).
- `midi_file_io.rs` — `src/engine/MidiFileIo.{h,cpp}`: the SMF reader (header / tracks, running status,
  meta events, unknown chunks skipped, SMPTE through seconds), note pairing, tempo / time-signature /
  track-name / key-signature / "Key:" text collection, the import model feeding `lynx-midi`'s
  `ParsedMidi`, `loadSong`, `importInto`, `loadNotes`, the SMF writer (tempo / signature / key / text
  tracks, per-channel note tracks), `writeNotes`, `savePattern`, `saveSong`, and `midiExportNotes` (the
  arrangement flattened, clips cut, muted clips and notes left out, Pattern Blocks expanded). It reuses
  `lynx-midi`'s import / key regions, `lynx-core`'s Song, tempo map, chance and Pattern Blocks.
- `safe_write.rs` — `src/engine/SafeWrite.h`: temporary file, checked writes, flush, size check, move;
  the target is untouched on failure.
- `media_pack.rs` — `src/engine/MediaPack.{h,cpp}`: the `LYNXFLC1` pack format (PCM WAV layout, samples
  as FLAC, header / trailer verbatim), pack / unpack / isPack, the 10 % and round-trip checks and the file
  helpers. FLAC is behind `FlacCodec` (JUCE's `FlacAudioFormat` in the C++).
- `stream_prefetcher.rs` — `src/engine/StreamPrefetcher.{h,cpp}`: the clip entries of mapped samples, the
  song length / tempo / mode update and the look-ahead read (4 s, wrapping the song). `PrefetchableSample`
  / `SampleLookup` stand in for the SampleLibrary, and `run_once` is the thread loop body.
- `audio_format.rs`, `ncw_format.rs`, `mp3_format.rs`, `wav_pack_format.rs` — `src/engine/NcwFormat.*`,
  `Mp3Format.*`, `WavPackFormat.*`: the format-reader logic (signature look, whole-file read, size cap,
  stream rewind on failure, metadata, channel reading with the last channel repeated and zeros past the
  end). The decoders (`core/Ncw.h`, `core/Mp3Decoder.h`, `core/WavPack.h`) are behind the `NcwDecoder` /
  `Mp3Decoder` / `WavPackDecoder` traits: `lynx-codecs` is empty, so no decoder is bound here. Failure
  paths match the C++ `fail()` exactly: every failure (signature, decode, empty) rewinds to 0 when
  `deleteStreamIfOpeningFails` is false (the MP3/NCW ports originally rewound to the look's start on
  signature failure and not at all on decode failure; fixed with tests for all three readers).
- `aac_encoder.rs` — `src/engine/AacEncoder.{h,cpp}`: the Linux / BSD branch (no system AAC encoder:
  `available()` false, the reason, `encode` fails with it) with the encoder behind `AacBackend`.
- `cv_wait.rs` — `src/platform/CvWait.h`: the timed condition-variable waits and the Windows rounding-up
  rule (`rounded_up_millis`). Tests include the three `Lighter190laTests.inc` cases (predicate already
  true, timeout never early incl. a fractional 2.5 ms, notify wakes) — added while `cargo test` was
  blocked by `lynx-fx` compile errors in deps, so unverified by a run at the time.
- `prefault_memory.rs` — `src/platform/PrefaultMemory.h`: `/proc/self/maps` parsing and the
  new-or-grown anonymous region selection with the per-region / total caps; the populate call
  (`madvise`) is a closure.
- `power_throttling.rs` — `src/platform/PowerThrottling.h`: the counted process opt-out, the thread
  opt-out, Pro Audio, and the state read, with the OS calls behind `PowerBackend` (`NoPowerThrottling`
  elsewhere).
- `helper_dock.rs` — `src/platform/HelperDock.h` + the helper policy of `src/core/HelperDock.h`: command
  line tokenizing, the accessory / prohibited / regular decision, applying the policy through `DockHost`
  (macOS `NSApp`; `NoDock` elsewhere) and reading another process's policy. Tests include the exact argv
  lists of `HelperDock190urTests.inc`'s `helperdock190ur_helpers_are_not_regular_apps` (same blockage
  note as the metronome enumeration).
- `thread_instructions.rs` — `src/platform/ThreadInstructions.h`: the counter wrapper and the
  difference, with `perf_event_open` behind `InstructionCounter` (`Unavailable` elsewhere).

Tests: `cargo test -p lynx-engine-host` → 57 passing.

### Batch 3

- `preview_player.rs` — `src/engine/PreviewPlayer.{h,cpp}`: the preview player outside the song graph
  (pending swap, loop / browser / editor gains, Browser range with a 10 ms fade, "preview in time" /
  `samples_to_next_beat`, Edison scrub, play position). Boundary: FL's sinc resampler (`flrs::`) is not
  bound; playback resamples linearly (metronome stand-in), so a rate-mismatched file is not bit-identical
  to FL's.
- `sample_library.rs` — the host slice of `src/engine/SampleLibrary.{h,cpp}`: reuses
  `lynx-engine-e::sample_library` (shared decoded cache, disk / stretch cache) and wires the decoder the
  C++ gets from JUCE's `AudioFormatManager`: `CodecDecoder` tries engine-e's extension decode, then
  `lynx-codecs::audio::decode` by signature (FLAC / MP3 / Ogg Vorbis / WavPack). `host_library()` and
  `load_for_preview()` are the host entry points.
- `generator_catalog.rs` — `src/engine/GeneratorCatalog.{h,cpp}`: the shared generator menu entries (FL's
  order / folders / sections), `next_midi_out_channel`, and entry construction. FL-engine / VFX / soundfont
  factories and scanned hosted plugins enter through `NativeSource` / `PluginSource` traits (the C++
  called them directly); hosted plugins sort case-insensitively by name.
- `audio_engine.rs` — slice of `src/engine/AudioEngine.{h,cpp}` and `AudioEngineSession.cpp`: the host
  glue over `Song` + `lynx-engine-e::transport::Transport` + `DeviceManager` + `PreviewPlayer` +
  `SampleLibrary` (record options, transport play / wait-for-input / count-in / stop / position, preview
  routing, and session slot-take / grid bookkeeping). Boundary: the rack render / audio callback stays in
  `lynx-engine`; this drives it through published transport and preview state.

## Remaining

- `src/engine`: the rest of `AudioEngine` / `AudioEngineSession` (rack-render audio callback / full
  session integration), `PluginHost`, `AraHost`, `ClapFormat`, `Vst2Format`, `JsfxFormat`,
  `PipeWireDevice`, `DllAsioDevice`, `Exporter` / `FlStudioExport`. Remote-control / project-file /
  package / session modules named here earlier are ported in other `lynx-engine-*` / formats crates
  (not duplicated here).
- `src/platform`: `MingwFixes` (the rest is done here or in `lynx-platform`).
- `src/plugin`: the JUCE `AudioProcessor` implementations and bank factories (the entries' identity,
  `ExportCatalog` / `ExportProcessor`, `LinkAnchor` and `AudioProcessorHost` are in `lynx-platform`).
- `src/bridge`: the JUCE / Windows application entry (the portable `Bridge32Main.cpp` state machine is in
  `lynx-platform`'s `bridge` module).
