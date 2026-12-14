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
  `unpack_samples`, `seek_sample64`, `md5_sum`, `tag`, and format getters).
  It mirrors `WavpackOpenFileInputEx64` / `WavpackUnpackSamples` without
  threads or file wrappers.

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
| `src/file.rs` | `open_utils.c` open path, `unpack_utils.c` sample loop, `unpack_seek.c` (`WavpackSeekSample64`, including the DSD decimation warm-up) |
| `src/tags.rs` | `tags.c` (`load_tag`, `valid_tag`, `editable_tag`), APE/ID3 structs in `wavpack_local.h` |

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
- **Seeking** (`WavpackFile::seek_sample` / `seek_sample64`, plus
  `sample_index` / `progress`): block-targeted like `unpack_seek.c`, also for
  hybrid-lossless (`.wvc`), multichannel and DSD (native and decimated PCM,
  with C's decimation reset + 16-frame warm-up). Differences from C: the
  ratio search in `find_sample` is a sequential header scan over the
  in-memory slice (same block found), a failed seek leaves the decoder at
  its old position, and seeking into a corrupt block reports failure instead
  of continuing with a muted block.
- **MD5 retrieval** (`WavpackFile::md5_sum`, `MODE_MD5` in `mode()`):
  `ID_MD5_CHECKSUM` is captured during metadata processing and by a scan of
  all block metadata at open (C's `seek_eof_information`, which scans near
  EOF on demand); `ID_ALT_MD5_CHECKSUM` only with `OPEN_ALT_TYPES`, 16-byte
  entries only, last one wins.
- **Tags** (`WavpackFile::tag` / `valid_tag` / `editable_tag`, `MODE_VALID_TAG`
  / `MODE_APETAG` in `mode()`): APEv2 (footer, header+footer, and
  header-at-start) and ID3v1 loading per `load_tag`, with item parsing
  (`key\0`, value size, item flags, value) and case-insensitive key lookup.
  Loaded only when `OPEN_TAGS` or `OPEN_EDIT_TAGS` is passed, as in C;
  `OPEN_EDIT_TAGS` rejects begins-file tags with C's error text. The
  vendored tree lacks `tag_utils.c`, so the `WavpackGetTagItem*` buffer
  semantics are expressed as slices instead.
- **RIFF wrapper retrieval** (`WavpackFile::wrapper_data` / `wrapper_bytes` /
  `free_wrapper`): `ID_RIFF_HEADER`/`ID_RIFF_TRAILER` payloads concatenated
  in file order, `ID_ALT_HEADER`/`ID_ALT_TRAILER` only with
  `OPEN_ALT_TYPES`, collected only with `OPEN_WRAPPER`, with C's
  `MAX_WRAPPER_BYTES` (16 MiB) pre-append cap. C captures the trailer only
  after decoding to EOF or `WavpackSeekTrailingWrapper`; here both parts
  are available at open from the in-memory scan.

## Not ported (returns a clear error, never wrong audio)

- **Legacy pre-4.0 WavPack** (`open_file3`, `unpack3.c`): the vendored tree
  does not include those sources; opening a legacy file returns the same
  "deprecated" error as the C build without `ENABLE_LEGACY`.
- Wrapper re-export on decode (writing `.wv` files): the decoder only
  retrieves stored wrapper bytes (below); it never emits WavPack data.

## Tests

`cargo test -p lynx-codecs-c` -> **30 unit + 58 fixture tests, all passing**
(16 of the fixture tests cover `seek_sample64`: fixed targets, random seek
sequences (deterministic LCG) checked against sequential decoding and the
reference `.raw` dumps, and position/progress invariants).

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
- random seek sequences (with partial reads between seeks) reproduce the
  sequential decode exactly for PCM, hybrid-lossless and multichannel
  fixtures, and the reference `.raw` for native DSD; for decimated DSD the
  position/progress/length invariants hold (PCM near a seek target differs
  from sequential by C's decimation-reset design);
- `decimate_dsd_reset` idempotence (double reset == single reset == fresh);
- MD5 retrieval: capture/gating unit tests, plus an in-test synthesized
  trailing `ID_MD5_CHECKSUM` block (no checked-in fixture carries one);
- tags: header/footer/ID3v1 load order, header+footer verification,
  begins-file read-only + `OPEN_EDIT_TAGS` rejection, corrupt/oversized
  descriptors ignored, item parsing incl. binary values and malformed
  tails — tags synthesized in-test per the `wavpack_local.h` layouts and
  attached to a real fixture (no checked-in fixture carries a tag);
- adversarial tag descriptors: footers claiming lengths past EOF,
  contains-header spans underflowing the file, oversized begins-file
  headers, partial magic, zero-item bodies, ID3v1-only 128-byte files, and
  APE spans overlapping the ID3v1 region;
- wrapper retrieval: `OPEN_WRAPPER` gating, byte-exact RIFF header from a
  fixture, synthesized trailer + ALT gating, truncated trailing block;
  MD5 multi-entry (last wins) and bad-length entries ignored.
- the 2-channel wrapper rejects >2 channels and DSD;
- multichannel decoding matches the reference for all 6 channels.
