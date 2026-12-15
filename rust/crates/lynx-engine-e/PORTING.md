# lynx-engine-e porting notes

Crate for the `src/engine` sources (and `src/core` / `asio` pieces they depend on) that are not in
`lynx-engine`, `lynx-engine-host`, `lynx-core` or `lynx-platform`.

Checked first for duplicates: `MidiFileIo`, `MidiSyncIo`, `DeviceGuard`, `Metronome` and `StandInAudioDevice`
are already in `lynx-engine-host`; `safeBufferSize`, `preferredLinuxDriver`, `MarkerPlan` and the take latency
live in `lynx-core` / `lynx-engine`. They are not ported again. Ordinary MIDI sender timing is
`lynx-engine-host`'s `MidiSyncIo`; the end-to-end tests here use it as a dev-dependency instead of copying it.

## Ported

- `input_drift.rs` — `asio/InputDrift.h` in full: the drift-compensated input FIFO, the PI controller
  (`updateRatio`, the raised target on an underflow), the 16-tap Kaiser-windowed sinc table, `recenter`, and
  the statistics. Tests from `tests/AsioDriftTests.inc`: clock difference (±300 ppm and 0, exclusive-mode),
  unity transparency at 15 kHz, and recovery from a 100 ms capture stall.
- `pw_channels.rs` — `src/core/PipeWireOrder.h`: `Port` and `inPortOrder`. Test from
  `tests/Hotfix01313Tests.inc` (stereo, a reversed 16-channel source, ports without `port.id`).
- `xxh3.rs` — XXH3-64 (seed 0) from the vendored `third_party/xxhash`, short and long paths. Checked against
  vectors from the C implementation (empty, 1, 3, 14, 100 and 5000 bytes).
- `cache_check.rs` — `src/core/CacheCheck.{h,cpp}`: `hash` / `Hasher`, `Verdict` and `describe`, the log
  (`setLogFile`, `reportRebuilt`, `reportDamaged`, `rebuiltCount`, `lastReport`, the 64 KB trim), the
  `*.str` and `*.pcm` headers and verification, sealed text caches and the sidecar. Tests from
  `tests/CacheCheck190tgTests.inc` (every flipped byte found, cuts, old formats, text and sidecar).
  Boundary: `Hasher` buffers (the C++ streaming state is not ported); the cache files are verified whole in
  memory as `verify` takes them.
- `sample_library.rs` — the cache half of `src/engine/SampleLibrary.{h,cpp}`: the process-wide decoded cache
  with single-flight (a path being decoded is waited for), content sharing by fingerprint, `findLoaded` /
  `forget` / `forgetShared`, the stretch cache by (path, ratio, method, …) using `lynx-engine`'s
  `time_stretch` / `time_stretch_mapped` / `time_stretch_span`, span entries by variant, `streamAboveSeconds`,
  the `*.pcm` LRU pruning, `MemoryUse`, the mono / analysis reads and the sample-file list. `SampleDecoder`
  is the JUCE `AudioFormatManager` boundary. Decoders: WAV (16 / 24 / 32-bit PCM, 32 / 64-bit float, plus
  FL's Ogg-in-WAV), AIFF / AIFC (PCM and float), MP3 (`lynx-codecs`), Ogg Vorbis (`lynx-codecs-b`) and
  WavPack (`lynx-codecs-c`) and FLAC (`lynx-codecs`); `MultiDecoder` dispatches by extension, and
  `decode_mapped` decodes from [`mapped_file`] instead of reading the file into RAM.
  The disk cache (`DiskCache`) writes verified `*.L.pcm` / `*.R.pcm` copies of samples longer than
  `stream_above_seconds` and reads them back without decoding; a damaged entry is dropped, decoded again and
  reported. The damaged-file handler is process-wide (`set_damaged_handler`, inline checks,
  `wait_for_cache_checks`) and `register_reloader` / `install_cross_engine_handler` ask every live engine to
  reload the sample, as the C++'s live-engine set does. `prefetchSample` is `touch` / `MappedSample::prefetch` /
  `PlaybackSource::prefetch`: one sample per 1024 frames over the range, and the first 3 s are read when a mapped
  file is opened.
- `mapped_file.rs` — a read-only `mmap` (the C++'s `juce::MemoryMappedFile`), cfg-gated: `mmap` / `munmap`
  on Unix with documented unsafe, a read into memory elsewhere.
- `unique_samples.rs` — `engine/UniqueSamples.h`: FL's "Make unique as sample". The `"<sample> - Part_<n>.wav"`
  naming (an earlier ` - Part_` suffix dropped, the next free number per folder + base), the folder rule (the
  project's `Samples` folder when its data folder is here, else the sample's), `make_plan` (audio clips with a
  channel and a file), `render` (a clip that plays what an earlier one plays copies its file; a cancel deletes
  every file made; a part that cannot render or write is left out) and `apply` (a copied channel with a unique
  name, the clip reset, its envelope shifted). `ClipRenderer` is `renderClipAudio` and `PartWriter` the WAV
  writer (`WavPartWriter` writes 32-bit float). The stored data folder is mapped by the `local_file` rule
  without lynx-platform's case-insensitive lookup.
- `transport.rs` — `src/engine/Transport.h`: the shared transport state (tempo overrides and Half speed,
  `ticksPerSample`, position, count-in, loop, seek, metronome, markers under the seqlock with
  `publishMarkers` / `readMarkers`, render-ahead block fields), plus the callback's position-request and
  count-in transitions (`takePositionRequests`, `countInSamples`, the count-in compare-exchange that a Stop
  wins). `AtomicF64` is local (it needs `swap` / `compare_exchange`).
- `audio_engine.rs` — pure helper `AudioEngine::tapper_mute_gain` from `AudioEngine::tapperMuteGain`
  (count-in / tapper mute curve, round 190my), and `AudioEngine::record_tick_for` from `recordTickFor`
  (a stopped clock uses the transport position minus the count-in left while not playing; otherwise the
  live clock moved back by the Master's heard latency when compensation is on), `preview_in_time_progress`
  (0 while prepared, -1 when no in-time preview plays, else the clamped position) and `preview_range_action`
  (clear or set the Browser range; reuses `lynx-engine-d`'s `browser_range`). The held-key state is
  `HeldKeys`: per-channel press/release counts (saturating at 255), the 128-bit held mask, the merged
  `held_input_keys`, one channel's `held_input_key_bits` and the last hit key. Rest of `AudioEngine`
  remains partial. Also ported from `AudioEngine.cpp`'s file-scope helpers: `embedded_sample_file_name`
  (the `<name>-<hash><ext>` an embedded sample is saved under — audio extension kept, `.wave` -> `.wav`,
  an earlier `-<8 lowercase hex>` and a type before it stripped so one export -> import cycle keeps one
  hash), `save_embedded_once` (reuse by exact bytes, else a sibling named by the full `cache_check::hash`
  with `report_rebuilt` logged, written through `lynx-engine-d`'s `safe_write`), `remote_fresh_targets`
  (channel/effect instance ids a remote transaction's staged song adds), `song_sample_paths` (the
  decode list: kind-filtered channel samples, all zone paths, effect sample paths, deduplicated — not
  `lynx-engine-d`'s export list of the same name), and `RecordingSettings` with `parse_recording_settings`
  / `recording_settings_text` for `recording.txt` (the C++ clamps; a tab-less `measured=` line stores 0
  under the empty setup key, as JUCE's `from/upToFirstOccurrenceOf(..., false)` reads it).
- `device_loss.rs` — `src/core/DeviceLoss.h`: `Device`, `Watch` (`update` / `reopened`, the user-choice and
  came-back-by-itself cases) and the reopen retry policy of `AudioEngine::watchAudioDevice` (one try every
  2 s, given up after 10). Tests for the lost / reopen / user-choice sequences and the retry.
- `midi_devices.rs` — `planMidiInputs`, `diffMidiDevices` (`src/core/Preferences.cpp`) and the engine's
  device-list state (`midiDeviceListVersion`, `lastMidiPorts`, the "first list gives no hint" rule) from
  `AudioEngine::enableAllMidiInputs`. Tests from `tests/Small190ghTests.inc` (open / close / reopen by name,
  gone listed once, the version + hint sequence of `MidiHotplugSelfTest`).
- `media_pack.rs` — `engine/MediaPack.{h,cpp}` in full: `is_pack`, the PCM WAV layout parser
  (`layout_of`, integer 16/24-bit, 1..8 channels, WAVE_FORMAT_EXTENSIBLE), `unpack` (decodes the FLAC
  payload via `lynx-codecs` and writes native samples back into the original WAV bytes) and `pack`
  (`pack_bytes` / `pack_file`): a minimal FLAC encoder in this module (fixed predictors orders 0-4 with a
  searched Rice parameter, verbatim subframes when smaller; independent channels, one Rice partition,
  STREAMINFO MD5 left zero/unset — no LPC or stereo decorrelation, so packs are larger than libFLAC
  level 5 but lossless), kept only at >=10% smaller and when it unpacks byte-identical, with the C++
  file gates (256 KiB minimum, 4 GiB maximum, `.wav` name) in `pack_file`. Tests: layout parsing, magic
  detection, bad-pack rejection, a byte-identical unpack roundtrip built from a real FLAC fixture, the
  `LiveTest.cpp` pack cases (s16 mono and s24 stereo sines pack; noise and float do not; a damaged pack
  is refused), encoder roundtrips at both depths (extremes, constants, silence, multi-block), and the
  file gates.
- `audio_check.rs` — `core/AudioCheck.{h,cpp}`: the first-start audio check verdict (no device / not
  reached / reached but not heard / works, the -40 dBFS peak threshold) and the ordered alternatives to try
  (other devices of the same type first, then other driver types in the system's order). Tests from
  `tests/Small190ghTests.inc`.
- `audio_device.rs` — the portable part of `AudioEngine`'s device layer: `DeviceSetup`, the saved setup
  tried first and the default device on failure, a refused switch keeping the old device, Linux's preferred
  driver, the safe buffer size, `currentLatency` (driver in/out, measured round trip, manual, PDC),
  `outputCompensationMs`, `heardLatencyMs`, the rate-change check and the channel-slot mapping. The OS is
  behind `DeviceBackend` / `AudioDevice`; `FakeBackend` is the stand-in used by the tests (the
  `DeviceChangeTest` stand-ins' shape: 8 kHz mono to 192 kHz 8-output, buffers 32…8192, a device that
  refuses to open).
- `audio_logger.rs` — `AudioLogger.{h,cpp}`: the Master tap, the "LYNX log <date> <time>.wav" file,
  24-bit stereo, `secondsWritten`, the drainer and the default folder. `LogSink` is the C++'s
  `AudioFormatWriter`; `WavFileWriter` is a real 24-bit PCM WAV writer. The background thread is the
  caller's (`tick` is the C++ `run` loop body).
- `pipewire.rs` — the portable part of `PipeWireDevice.{h,cpp}`: the type name, the registry's node / port
  bookkeeping from hot-plug events, "Default" following the system default, a named device pinned with a
  fallback to the default when it goes away, the device list, and `describePipeWire`. `probe_live` is the real
  driver body on Linux: `libpipewire-0.3.so.0` loaded with `dlopen` (no link-time dependency), its version
  with `pw_get_library_version` and whether a daemon answers (`pw_thread_loop_new` / `pw_context_new` /
  `pw_context_connect`), every call documented as unsafe. The test that calls it is opt-in
  (`LYNX_PIPEWIRE_LIVE=1`).
- `dll_asio.rs` — the portable part of `DllAsioDevice.{h,cpp}`: the `path|{clsid}` spec (quoted paths,
  default type / device names), the built-in `lynx-asio.dll` decision, and the start-up prewarm state
  machine (started / done / taken / quick init / report / bounded wait that marks a driver hung). The DLL,
  COM and ASIO driver are behind `AsioFactory` / `AsioType` / `AsioDevice`.

Tests: `cargo test -p lynx-engine-e` → 119 in the library + 9 integration
(`tests/audio_device_end_to_end.rs`, `tests/audio_engine_end_to_end.rs`, `tests/midi_end_to_end.rs`) = 128 passing
(the library count also includes the `media_pack` pack-side tests ported alongside).

## Remaining

- `AudioEngine.{h,cpp}` / `AudioEngineSession.cpp`: the device / clock / latency / transport-state slices
  are ported (render-ahead itself is in `lynx-engine`). The rest (the audio graph, the callback's rendering
  and recording, the take pipeline, project / plugin handling, and the session recording side) needs the
  whole engine and the many other crates it drives; it is not in this crate.
- `SampleLibrary.{h,cpp}`: NCW decodes here through `lynx-formats-d`; M4A/AAC only decode when a
  `SystemAudioDecoder` is supplied (the app's system decoder, none on Linux) and `.speech` has no decoder in
  the tree. Decoded samples are still held in RAM: the disk cache avoids decoding, but `SampleData` has no
  memory-mapped variant, so the C++'s mapped playback is not reproduced.
- `PipeWireDevice.cpp` stream / registry callbacks and `DllAsioDevice.cpp` COM / ASIO: real driver bodies.
  PipeWire's version / daemon probe is done; the stream creation and the registry listener are a much larger
  unsafe surface. ASIO is Windows-only: the `x86_64-pc-windows-gnu` target is installed, but the ASIO SDK's
  C++ interface is not bound in Rust and there is no Windows CI here to run it, so no unverified unsafe code
  is shipped.
- `AudioLogger`'s thread: the caller owns it.
- `MidiOutPortTest.cpp` / `MidiHotplugTest.cpp` full self-tests: their portable decision logic and the
  sender end-to-end checks are in the tests; the app-level `--selftest` wiring is not.
