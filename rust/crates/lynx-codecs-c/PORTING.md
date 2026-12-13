# lynx-codecs-c porting notes

WavPack decoding, ported from the vendored official decoder in
`third_party/wavpack` (BSD license, Copyright (c) 1998-2024 David Bryant) and
the LYNX SHARE wrapper `src/core/WavPack.{h,cpp}`.

No C++ files or other crates were touched. The port is safe Rust with no
`unsafe`, no stubs and no `todo!()`.

## Public API

- `DecodedAudio { channels: Vec<Vec<f32>>, sample_rate: f64 }` and
  `decode_wavpack(&[u8]) -> Option<DecodedAudio>` mirror `lynx::decodeWavPack`:
  a complete in-memory `.wv` file in, planar float channels out, 1-2 channels
  only, `None` for invalid/unsupported input.
- `decode_wavpack_result` returns the reason instead of `None`.
- `WavpackFile` is the lower-level decoder (`open`, `open_with_flags`,
  `unpack_samples`, and format getters). It mirrors
  `WavpackOpenFileInputEx64` / `WavpackUnpackSamples` without threads, tags or
  file wrappers.

## Ported files

| Rust | C / C++ source |
| --- | --- |
| `src/lib.rs` | `src/core/WavPack.cpp` (`decodeWavPack`) |
| `src/header.rs` | `include/wavpack.h`, `read_next_header`, `WavpackVerifySingleBlock` |
| `src/bitstream.rs` | bitstream macros in `wavpack_local.h`, `bs_open_read` |
| `src/tables.rs` | `entropy_utils.c`, `common_utils.c` tables |
| `src/entropy.rs` | `read_words.c`, `read_entropy_vars`, `read_hybrid_profile`, `update_error_limit`, `wp_log2`, `wp_exp2s` |
| `src/decorr.rs` | `decorr_utils.c` weight math, `decorr_mono_pass`, `decorr_stereo_pass` |
| `src/dsd.rs` | `unpack_dsd.c` (`init_dsd_block`, `unpack_dsd_samples`, `decimate_dsd_*`) |
| `src/floats.rs` | `unpack_floats.c`, `WavpackFloatNormalize` |
| `src/stream.rs` | `open_utils.c` metadata parsing / `unpack_init`, `unpack.c`, `fixup_samples` |
| `src/file.rs` | `open_utils.c` open path, `unpack_utils.c` sample loop |

## Supported

- Block/header scanning, metadata framing, block checksum verification
  (including malformed-block rejection) and CRC checking of decoded audio.
- All lossless decorrelation terms used by the encoder: `-3..-1`, `1..8`,
  `17`, `18`, joint stereo, false stereo, and multi-block files.
- Entropy decoding for lossless and hybrid streams, including the
  `LIMIT_ONES` escape and median adaptation.
- Hybrid **lossy** and **lossless** decoding (`.wvc` correction via
  `WavpackFile::open_with_correction` / `open_with_flags_and_correction`),
  matching the reference decoder's output.
- **DSD** (`ID_DSD_BLOCK`, `unpack_dsd.c`): stored (mode 0), fast/range-coded
  (mode 1), and high/adaptive binary arithmetic (mode 3), in both native
  (`OPEN_DSD_NATIVE`) and decimated PCM (`OPEN_DSD_AS_PCM`) modes. Default
  `WavpackFile::open` and `decode_wavpack` still reject DSD unless
  `OPEN_DSD_NATIVE` or `OPEN_DSD_AS_PCM` is passed, matching the C++ wrapper.
- Multichannel block chains in `WavpackFile` (the C++ wrapper's
  `OPEN_2CH_MAX` still reduces to two channels, as in the original).
- 8/16/24/32-bit integer data, 32-bit float data, `INT32_DATA` / `WVX`
  extended bits, `FLOAT` shift/zero/exception metadata, sample-rate and
  channel metadata.
- Files with non-zero initial block index are rebased like the C decoder.

## Not ported (returns a clear error, never wrong audio)

- **Seeking** (`unpack_seek.c`, `WavpackSeekSample` / `WavpackSeekSample64`):
  not needed by the in-memory full-file decoder.
- **Legacy pre-4.0 WavPack** (`open_file3`, `unpack3.c`): the vendored tree
  does not include those sources; opening a legacy file returns the same
  "deprecated" error as the C build without `ENABLE_LEGACY`.
- Tags, RIFF/wrapper export and MD5 retrieval: not needed by the audio
  wrapper and not exposed; metadata for them is validated and skipped.

## Tests

`cargo test -p lynx-codecs-c` -> **19 unit + 33 fixture tests, all passing**.

Fixtures in `tests/fixtures/` were produced with the official C encoder
(`wavpack` 5.9.0, available in this environment) and the expected PCM is
`wvunpack --raw` output, checked in as `.raw`. Covered: mono/stereo 8/16/24/32-bit,
float (simple and mixed exponents/zeros), fast/high/very-high/extra modes,
joint stereo, false stereo, hybrid lossy (stereo and mono), hybrid lossless
with `.wvc` (stereo, cross-decorrelation, float, mono), DSD (stored, fast,
high; mono and stereo; native and decimated PCM), multiple blocks,
and 6-channel multichannel. Decorrelation terms observed across fixtures:
`-3,-2,-1,1,2,3,4,5,6,8,17,18`.

Also tested:

- truncated files at many lengths never panic;
- 200 deterministic byte corruptions never panic;
- the 2-channel wrapper rejects >2 channels and DSD;
- multichannel decoding matches the reference for all 6 channels.
