# lynx-formats-d porting notes

Sample file readers, sample I/O and the sample library's caches from the engine and core sources.
Depends on `lynx-formats`, `lynx-core`, `lynx-codecs`, `lynx-codecs-b`, `lynx-codecs-c` and (for time
stretching) `lynx-engine`. The build script compiles the vendored xxHash for [`cachecheck`].

## Ported

### Format readers

- `audio.rs` — `DecodedAudio`, the Rust stand-in for a JUCE `AudioFormatReader`'s output: planar float
  channels, rate, bit depth, float flag, and a `read` that zeros past the end / repeats the last channel
  like the C++ readers.
- `mp3_format.rs` — `src/engine/Mp3Format.{h,cpp}`: the LYNX MP3 reader (format name, `.mp3 .mp2 .mpga`),
  the quick `looks_like_mp3` head check, whole-file decoding with FL Studio's timing, the
  `metadataValues` (layer, first bitrate, header frame samples, encoder delay / padding) and the decoder
  id. The decoder is `lynx_codecs::mp3decoder` (`src/core/Mp3Decoder`, minimp3).
- `wavpack_format.rs` — `src/engine/WavPackFormat.{h,cpp}`: FL's `.wv` samples through
  `lynx_codecs_c::decode_wavpack`.
- `ncw.rs` — `src/core/Ncw.{h,cpp}`: Kontakt's NCW decoder (block table, delta / raw sub-blocks,
  mid / side, float bit patterns, the frame bound, `to_wav` with a local port of the no-loop / no-root
  `msimport::wavFile`).
- `ncw_format.rs` — `src/engine/NcwFormat.{h,cpp}`: the reader wrapper (signature, 2 GiB limit).
- `wav.rs` — the RIFF WAVE reader (including the RF64 / BW64 spellings, with the `ds64` chunk's
  64-bit data size): PCM 8 / 16 / 24 / 32-bit and IEEE float 32 / 64-bit (including
  `WAVE_FORMAT_EXTENSIBLE`), planarised into [`DecodedAudio`], plus `decode_smpl_loop` for the first
  `smpl` loop (`Loop0Start`, `Loop0End + 1`). FL's Ogg-in-WAV (fmt 0x674F/0x6750/0x6751) is refused
  here and decoded by `sample_io`'s Ogg path. An integer PCM depth with no decoder (12, 20, …) comes
  back as silence frames, as `tools/WavReader.h`'s `read` returns 0.0f for it while still counting
  `bits / 8` bytes per sample; a sub-byte depth (below 8) is refused (the C++ reader would divide by
  zero). IEEE-float depths other than 32 / 64 are refused (JUCE's reader does).
- `aiff.rs` — the AIFF / AIFF-C reader: integer PCM 8 / 16 / 24 / 32-bit big-endian (`NONE` / `twos`),
  AIFC `sowt`, 32 / 64-bit float (`fl32` / `FL32` / `fl64` / `FL64`), G.711 µ-law / A-law, and Apple's
  IMA4 ADPCM, with the 80-bit extended sample rate. MACE 3/6 (`MAC3` / `MAC6`) and GSM (`GSM `) are
  refused (`REFUSED_COMPRESSIONS`): no MACE/GSM reference decoder is vendored in `third_party`
  (checked — none is there), JUCE's AIFF reader does not decode them either, and an unvalidated port
  cannot be checked against a reference the way IMA4 is. They are never mis-decoded as PCM.
- `flac.rs` — the FLAC reader, a pure Rust port of the format the vendored
  `third_party/ysfx/thirdparty/dr_libs/dr_flac.h` implements: STREAMINFO, frame headers (UTF-8-coded
  numbers, block-size / sample-rate extras), constant / verbatim / fixed / LPC subframes, Rice and raw
  residual partitions, wasted bits, left / right / mid-side decorrelation, and the CRC-8 header,
  CRC-16 frame and STREAMINFO MD5 checks. Integer samples become floats in −1 … 1.

### CacheCheck

- `cachecheck.rs` — `src/core/CacheCheck.{h,cpp}`:
  - XXH3-64 (`hash`) and the streaming `Hasher`. XXH3 is the vendored xxHash
    (`third_party/xxhash`) compiled through `src/xxhash_shim.c` by `build.rs` (the C++ includes the same
    header inline): the hashes must stay bit-exact with cache files other LYNX versions write. The test
    checks xxHash's own empty-input vector and that streaming equals one-shot.
  - `Verdict` + `describe`, the log (`set_log_file`, `report_rebuilt`, `report_damaged`,
    `rebuilt_count`, `last_report`, kept under 64 KB).
  - `str` (the `LYNXSTR2` 64-byte header with the XXH3 seal, version-1 detection, stereo `-2`,
    `make_header`, `read_header`, `verify`), `pcm` (`LYNXPCM2` 32-byte header, `make_header_start`,
    `verify`), sealed text (`seal_text` / `unseal_text`) and sidecars (`sidecar_text` /
    `sidecar_matches`).

### Content sharing

- `contentshare.rs` — `src/core/ContentShare.h`: `hash_bytes` (the multiply-xorshift word mixer, bit-exact with
  the C++) and `enabled` (`LYNX_CONTENT_SHARE=0` turns sharing off, read once). `sample_library`'s content
  sharing now matches the C++ `contentPrint` / `sameContent` / `shareContent`: left then right samples, the
  fields array (rate, loop, ACID beats, slice markers, bits, float flag; cropped/from/to at the C++ defaults —
  this crate's `Sample` carries no crop), then marker starts, all hashed with `hash_bytes`; sharing only for
  in-RAM samples with frames, several candidates per print, dead ones pruned. (Shortcut: a print is made with a
  copied byte buffer per channel; upgrade to a zero-copy view if load profiling ever shows it.)

### Cache budget

- `cachebudget.rs` — `src/core/CacheBudget.h`: `Entry` and `to_prune` (the least recently used first,
  down to 3/4 of the limit), used by `sample_library`'s `prune_pcm_cache` / `prune_stretch_cache`.

### AAC

- `aac.rs` — `src/engine/AacEncoder.{h,cpp}`: the interface, the portable channel / rate / bitrate
  handling, and the Linux / BSD implementation (`available()` false, its reason, `encode` failing with
  it).
- `aac_macos.rs` — `src/engine/AacEncoderMac.cpp`, `cfg(target_os = "macos")`: AudioToolbox
  `ExtAudioFile` (M4A file, AAC-LC) and CoreFoundation FFI.
- `aac_windows.rs` — `src/engine/AacEncoderWindows.cpp`, `cfg(windows)`: Media Foundation Sink Writer
  (MPEG-4 sink, AAC encoder MFT) through raw COM vtables, with the SDK's GUIDs written out.
  Both OS modules are type-checked on any host with
  `cargo check -p lynx-formats-d --tests --features os-typecheck`; the feature only exists for that
  check (they cannot link or run elsewhere).

### Sample I/O and the library

- `sample_io.rs` — the file handling of `src/engine/SampleLibrary.cpp`:
  - `extract_ogg_from_wav`: FL's WAV whose `data` chunk is Ogg Vorbis (fmt tags 0x674F / 0x6750 / 0x6751);
  - `decode`: the `createReader` dispatch for what this crate can read (FL Ogg plain or in a WAV, FLAC,
    AIFF, MP3, WavPack, NCW), never trying M4A / AAC by content;
  - `decode_file` / `read_mono` / `read_mono_file` / `read_for_analysis` / `read_for_analysis_with_extras`;
  - `read_wav_extras` / `read_wav_extras_file` (`cue `, `LIST`, `acid`, `strc` chunks via
    `lynx_engine::audio_edit::decode_wav_extras`);
  - re-exports the `lynx_core::samplefiles` helpers rather than copying them.
- `sample_library.rs` — the cache, streaming and stretch parts of `SampleLibrary.cpp`:
  - `Sample` / `Channel`: a sample is in RAM or memory-mapped from the disk cache (`mmap` on Unix,
    `CreateFileMapping` / `MapViewOfFile` on Windows — `src/mmap_windows.rs`, `cfg(windows)`, also
    type-checked by `--features os-typecheck` — a plain read elsewhere) with its pages locked where
    the system allows it (`mlock` on Unix; on Windows the C++ `lockedpages` working-set raise plus
    `VirtualLock` / `VirtualUnlock`, counted by `locked_bytes`; `LYNX_STRETCH_MAP=0` disables it);
    WAV `smpl` loops and `cue `/`LIST`/`acid`/`strc` extras are populated on load, an in-RAM copy is
    capped at ten minutes as in `decode` (the streamed copy is not), streamed cache files are
    stamped used on a hit (`markUsed`) and pruned once in the background, and `prefetch_sample`
    touches mapped pages in a time range;
  - the app's system decoders: `set_video_sound_decoder` / `set_sound_file_decoder` (the C++
    `SampleLibrary::setVideoSoundDecoder` / `setSoundFileDecoder`) — a video's sound track and an
    M4A / AAC load through the WAV the app's decoder wrote, keyed on the WAV / the M4A itself
    respectively, and not at all without a decoder; `is_video_path` is `videotrack::isVideoPath`;
  - a process-wide cache: weak references by path, one decode per path across threads (loading set +
    condition variable), and content sharing;
  - disk streaming through [`cachecheck`]'s `LYNXPCM2` files, `.R.same` / `.R.diff` markers (a stereo
    file whose channels match keeps one channel), `prune_pcm_cache`;
  - cache checks: inline (`set_inline_cache_checks`) or in the background thread
    (`wait_for_cache_checks`), with the damaged-cache handler (`set_damaged_handler`): a failed file is
    logged, deleted, decoded again and handed to the handler;
  - the time-stretch cache: `load_stretched` / `load_stretched_mapped` / `load_stretched_span` use
    `lynx-engine`'s stretchers, keyed by the real per-method stretcher fingerprint
    (`stretch_fingerprint`: a fixed test signal stretched by this build) plus Complex Pro's own
    separate fingerprint (`pro_fingerprint` / `pro_fingerprint_key`, the C++ `proFingerprintKey`:
    `|pf…` only for a Complex method that bakes pitch, appended after the options key), with memory
    and `LYNXSTR2` disk caches (written through a sibling temp file and moved over whole, pruned
    once before the first write, stale `*.str.*.tmp` cut short by quitting pruned with them;
    `LYNX_STRETCH_DISK=0` keeps stretches in memory only, and a span read back from disk gets
    `copySpanInfo`'s scaled loop and beats), `prune_stretch_cache`, `find_loaded`,
    `forget` / `forget_shared` and `memory_use`.
  - `memory_use` counts a decoded copy shared by several paths once, and reports the stretched copies
    mapped from the disk cache separately (`stretched_mapped`, `stretched_mapped_bytes`).
  - `locked_stretched_bytes` (`SampleLibrary::lockedStretchedBytes` +
    `lockedpages::lockedBytes`): a weak registry of the live mapped stretched copies, queried with
    `mincore` on Unix / `K32QueryWorkingSetEx` on Windows, -1 when the system will not say.
  - The C++ keeps the source's bit depth / float flag beside the mapped audio; a cache hit here reports
    32-bit float data (the audio is float either way).

## Already ported elsewhere (skipped)

- `src/core/SampleFiles.h` → `lynx-core/src/samplefiles.rs`.
- `src/engine/MediaPack.{h,cpp}` → `lynx-engine-host/src/media_pack.rs`.

## Tests

`cargo test -p lynx-formats-d` → 106 unit + 3 robustness passing. The OS AAC and Windows mmap modules additionally
type-check with `--features os-typecheck`.

- `ncw`: the `Formats190iiTests.inc` NCW writer as a test helper; delta / raw / mid-side / float /
  24-bit, bad widths, a huge frame count, and a mutation fuzz.
- `mp3_format` / `wavpack_format`: real fixtures, metadata, wrong formats, truncation and byte-mutation
  fuzz (never panics).
- `aiff`: constructed PCM / `sowt` / float, real AIFF and AIFC fixtures, IMA4 against ffmpeg's decoded
  reference, unknown compressions, and MACE 3/6 + GSM refused (`REFUSED_COMPRESSIONS`).
- `flac`: exact WAV round trips (16-bit stereo, 24-bit mono, LPC), CRC-8 / CRC-16 / MD5 failure
  detection, truncation and mutation fuzz, 6-channel 24-bit and 8-channel fixtures, a hand-built
  20-bit STREAMINFO (odd-depth) verbatim frame checked against ffmpeg's decode, and reserved
  frame-header codes (rate 15, bits-per-sample 3/7) refused.
- `cachecheck`: the reference XXH3 vector and streaming, every flipped byte of a `.str`, a `.pcm`, a
  sealed text and a sidecar, cuts, old formats, and a mismatched rate / length.
- `sample_io`: Ogg-in-WAV extraction, extension helpers, MP3 mono / analysis reads, system-decoded
  extensions, content over a wrong extension, missing / junk files.
- `sample_library`: streaming and read-back, a 1.5M-frame (~34 s) AIFF streamed through the default
  threshold and read back from the disk cache alone, `.R.same` / `.R.diff`, a damaged cache decoded
  again, a damaged stretch copy rebuilt, content sharing, span stretching, the per-method
  fingerprint, Complex Pro's separate `|pf…` fingerprint in the stretch key, pruning and memory
  accounting.
- `cachebudget`: the `Perf167Tests.inc` least-recently-used pruning case.
- `contentshare`: `hash_bytes` vectors compiled from the C++ header, plus the sharing semantics: same audio
  with a different loop / markers / beats is not the same content, dead candidates are pruned, and two WAV
  copies differing only by their `smpl` loop are not shared (identical ones still are).
- `sample_library`: a decoded copy shared by two paths is counted once by `memory_use`.
- `aac`: the platform availability, channel / rate / bitrate preparation.
- `locked_stretched_bytes`: `mincore` resident-page counts on touched pages,
  null/empty ranges, and the stretched-copy weak registry lifecycle.

## Remaining

- `CacheCheck`'s consumers outside this crate (FL's plugin database text cache, the SoundFont preset
  index) stay with their own crates; only the text / sidecar helpers are provided here.
- FLAC: more than 8 channels cannot occur (STREAMINFO's channel field is 3 bits); 6- and
  8-channel streams and odd STREAMINFO depths (20-bit) are fixture-checked. A frame whose
  header bit depth differs from STREAMINFO's is decoded at the frame's depth and scaled by
  STREAMINFO's, as dr_flac does.
- AIFF-C MACE 3/6 and GSM stay refused until a reference decoder is vendored in `third_party` to
  validate a port against (see `REFUSED_COMPRESSIONS` in `aiff.rs`).
- Windows / macOS AAC encoding and the Windows mmap/`VirtualLock` path cannot be linked or run on
  this host; they are only type-checked (`--features os-typecheck`).
