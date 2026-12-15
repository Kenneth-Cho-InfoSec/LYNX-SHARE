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
| `src/bitstream.rs` | bitstream macros in `wavpack_local.h`, `bs_open_read`, `bs_close_read` |
| `src/tables.rs` | `entropy_utils.c`, `common_utils.c` tables |
| `src/entropy.rs` | `read_words.c`, `read_entropy_vars`, `read_hybrid_profile`, `update_error_limit`, `wp_log2`, `wp_exp2s` |
| `src/decorr.rs` | `decorr_utils.c` weight math, `decorr_mono_pass`, `decorr_stereo_pass` |
| `src/dsd.rs` | `unpack_dsd.c` (`init_dsd_block`, `unpack_dsd_samples`, `decimate_dsd_*`) |
| `src/floats.rs` | `unpack_floats.c`, `WavpackFloatNormalize` |
| `src/stream.rs` | `open_utils.c` metadata parsing / `unpack_init`, `unpack.c`, `fixup_samples` |
| `src/file.rs` | `open_utils.c` open path, `unpack_utils.c` sample loop, `unpack_seek.c` (`WavpackSeekSample64`, including the DSD decimation warm-up), `WavpackSeekTrailingWrapper`, `WavpackCloseFile` / `install_close_callback` (`common_utils.c`) |
| `src/tags.rs` | `tags.c` (`load_tag`, `valid_tag`, `editable_tag`, `free_tag`), APE/ID3 structs in `wavpack_local.h` |
| `src/endian.rs` | `common_utils.c` (`WavpackLittleEndianToNative`, `WavpackNativeToLittleEndian`, `WavpackBigEndianToNative`, `WavpackNativeToBigEndian`) |
| `src/config.rs` | `wavpack.h` (`WavpackConfig`, `CONFIG_*`, `QMODE_*`), decode-side config fill in `open_utils.c` |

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
- **Information getters** (`common_utils.c`): `channel_mask`,
  `reduced_channels`, `float_norm_exp`, `version`, `file_format`,
  `file_extension`, `qualify_mode`, `error_message`, `lossy_blocks`,
  `num_samples` / `sample_index32` (32-bit truncations), `file_size` /
  `file_size64`, `ratio`, `average_bitrate(count_wvc)`, `instant_bitrate`,
  `channel_layout(reorder)`, `channel_identities`, plus
  `library_version` / `library_version_string` in `lib.rs`. `mode()` now
  carries every `WavpackGetMode` bit (HIGH/VERY_HIGH pre-0x405 rule, FAST,
  EXTRA with xmode, SFX, DNS 0x407+ rule, qmode in the top byte), backed by
  the `xmode`, `ID_ALT_EXTENSION`, channel-identity and channel-reordering
  storage in `process_metadata` (first identities block wins; reordering
  entries >= channel count clamp to 0, missing entries fill with identity).
- **Endian conversions** (`endian.rs`, re-exported at the crate root):
  `D`/`L`/`S` words, digit skips, unknown tokens ignored, as in C. A
  truncated tail (format demands more bytes than remain) is left untouched
  instead of walking off the buffer as C does.
- **Tag item getters** (`WavpackFile::num_tag_items` / `get_tag_item` /
  `get_tag_item_indexed`, also on `LoadedTag`): slice semantics for the
  `WavpackGetTagItem*` family, derived from the in-repo layouts since
  `tag_utils.c` is not vendored — APE items split into text/binary classes
  by `APE_TAG_TYPE_BINARY`, counts follow the parsed items; ID3v1 tags
  expose the non-empty struct fields as Title/Artist/Album/Year/Comment
  items in struct order (genre byte excluded: no in-repo name table).
- **Config snapshot + samples-in-frame**: `WavpackFile::config()` returns
  the decode-filled `WavpackConfig` (flags, channels/mask, bits/bytes,
  stored float norm exp, raw sample rate, xmode, qmode, MD5 state;
  encode-only fields zero), and `num_samples_in_frame()` returns the
  current block's `block_samples` (no in-repo call site or vendored impl;
  semantics forced by the name and the single candidate header field).
  The encoder side (`WavpackSetConfiguration` validation, packing) is in
  `pack_utils.c`, not vendored, and is not ported.
- **RIFF wrapper retrieval** (`WavpackFile::wrapper_data` / `wrapper_bytes` /
  `free_wrapper` / `seek_trailing_wrapper`): `ID_RIFF_HEADER` payloads are
  collected at open (an in-memory scan, like `scan_md5`);
  `ID_RIFF_TRAILER` payloads are captured with C's timing — by
  `read_wrapper_data` in `process_metadata` when the block carrying them
  is decoded (or a trailer in a pre-audio block, at open), or on demand
  by `WavpackSeekTrailingWrapper` (`seek_trailing_wrapper`, the
  `seek_eof_information` EOF scan, which appends unconditionally and
  leaves the decode position untouched). `ID_ALT_HEADER`/`ID_ALT_TRAILER`
  only with `OPEN_ALT_TYPES`, nothing without `OPEN_WRAPPER`, C's
  `MAX_WRAPPER_BYTES` (16 MiB) pre-append cap on the decode path, and
  the matching `WavpackUnpackSamples` stop once the wrapper buffer is
  full. The one divergence from C: header payloads anywhere in the file
  are collected at open, not only those in blocks processed at open.
- **Close / resource release** (`WavpackFile::close` /
  `install_close_callback`, `LoadedTag::free_tag`): `WavpackCloseFile`
  adapted to safe Rust — the close callback runs once (taken, so an
  explicit `close()` plus the drop at scope end fires it only once),
  streams are freed, the wrapper cleared (`WavpackFreeWrapper`), the
  APE tag data released (`free_tag`, which in C frees only the data
  buffer and leaves the header/ID3 structs, so `valid_tag()` still
  reports the kind), channel identities/reordering dropped and the DSD
  decimation context destroyed. `close()` also runs on drop; a closed
  file decodes nothing further. C frees the whole context (and its
  metadata list, which this port never stores); here the object remains
  but emptied. Also ported here: `store_weight` (`entropy_utils.c`, the
  encoder-side pair of `restore_weight`), the `MODE_*` / `WP_FORMAT_*` /
  `OPEN_FILE_UTF8` / `OPEN_THREADS_*` / `WAVPACK_MAX_CHANS` constants
  from `wavpack.h` (thread flags are ignored: no worker threads).

## Not ported (returns a clear error, never wrong audio)

- **Legacy pre-4.0 WavPack** (`open_file3`, `unpack3.c`): the vendored tree
  does not include those sources; opening a legacy file returns the same
  "deprecated" error as the C build without `ENABLE_LEGACY`.
- Wrapper re-export on decode (writing `.wv` files): the decoder only
  retrieves stored wrapper bytes (below); it never emits WavPack data.
- `WavpackGetTagItem*` C buffer semantics (`tag_utils.c`, absent from the
  vendored tree): exposed as slices instead (see Supported).
- Encoder-side API (`WavpackOpenFileOutput`, `WavpackSetConfiguration*`,
  `WavpackPackSamples`, `WavpackGetEncodedNoise`,
  `WavpackUpdateNumSamples`, `WavpackGetWrapperLocation`,
  `WavpackOpenRawDecoder`, tag editing `WavpackAppendTagItem` /
  `WavpackDeleteTagItem` / `WavpackWriteTag`): their implementations
  (`pack_utils.c`, `tag_utils.c`, the raw-decoder source) are not in the
  vendored tree — only prototypes in `wavpack.h`/`wavpack_local.h` — so
  there is nothing in-repo to port them from.

## Tests

`cargo test -p lynx-codecs-c` -> **47 unit + 83 fixture tests, all passing**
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
  fixture, synthesized trailer + ALT gating with C's timing (header at
  open, trailer via `seek_trailing_wrapper` or on decoding into the
  trailing block, position restored), truncated trailing block,
  and the full-buffer stop in the sample loop (16 MiB cap, strict `>=`);
- close/free_tag: wrapper cleared, APE data released (header still
  reports `valid_tag` per C), streams emptied, close callback fires
  exactly once across explicit `close()` + drop (and on drop alone),
  ID3 tag untouched by `free_tag`; `store_weight` exact values,
  clipping and full `store∘restore` byte round-trip; `MODE_*` /
  `WP_FORMAT_*` / `OPEN_*` constants matching `wavpack.h` and `mode()`;
  MD5 multi-entry (last wins) and bad-length entries ignored.
- information getters: mode bits for fast/high/very-high/float/hybrid/DNS/DSD
  fixtures, channel masks and identities (mono/stereo/6-channel), ratio and
  file-size formulas, average bitrate on the >0.1 s multi-block fixture,
  instant bitrate from the loaded block, DSD qualify mode/extension/format,
  plus synthesized trailing `ID_ALT_EXTENSION` (alphanumeric filter) and
  `ID_NEW_CONFIG_BLOCK` (format/qmode/layout/reordering clamp) blocks;
- tag item getters: text/binary class split, per-class indexed order and
  key lookup on synthesized APE tags, ID3v1 field items in struct order,
  empty without `OPEN_TAGS`;
- endian conversions: LE/BE/native word values checked against `to_ne_bytes`
  of the same integers, round-trip identity, digit skips/unknown tokens,
  truncated tails left untouched;
- config snapshot and `num_samples_in_frame`: header-derived fields on
  stereo/very-high/DSD/float/hybrid fixtures, frame size tracking block
  boundaries in the multi-block fixture;
- the 2-channel wrapper rejects >2 channels and DSD;
- multichannel decoding matches the reference for all 6 channels.
