# lynx-codecs-b: Ogg Vorbis decoding

Port of the Ogg Vorbis loader in `src/core/OggVorbis.{h,cpp}` and its decoder.

## What is ported

| C source | Rust |
| --- | --- |
| `src/core/OggVorbis.cpp` (`isOggWav`, `isOggStream`, `decode`, page loop, chained links, channel limit) | `src/lib.rs` |
| stb_vorbis pushdata (`open_pushdata`/`decode_frame_pushdata`/`flush_pushdata`) + short conversion (`get_frame_short*`, `get_samples_short_interleaved`, `decode_memory`) | `src/pushdata.rs` |
| stb_vorbis pull over a slice (`open_memory`/`open_file_section` semantics, `seek`/`seek_frame`/`seek_start`, `stream_length_*`, `get_sample_offset`, `get_*_short/float`) | `src/pushdata.rs` (`PullDecoder`) |
| libogg `ogg_sync_pageout` / `ogg_stream_pagein` / `ogg_stream_packetout` (as used by the wrapper) | `src/ogg.rs` |
| `third_party/stb_vorbis/stb_vorbis.c` (setup, codebooks, floor 1, residues, coupling, MDCT, windowing) | `src/vorbis.rs` |
| stb's optimised `inverse_mdct` and twiddle/window/bit-reversal tables | `src/mdct.rs` |
| Floor 0 (`floor0`/`lsp` from the Vorbis spec, as implemented by libvorbis) | `src/vorbis.rs` |

The public API is `is_ogg_wav`, `is_ogg_stream`, `decode`, plus the seeking
helpers `find_seek_page` and `decode_from`. `decode` returns a
`Decoded { sample_rate, channels, data }` with one `Vec<f32>` per channel.

Pushdata (`PushDecoder`): bytes are buffered internally (`push` in any
chunking, partial pages held unconsumed); `decode_frame` returns
`(consumed, Option<PushFrame>)` — consumed counts garbage scanned + pages
delivered during the call, `None` frame means need-more/finished, and the
first packet of a link returns a 0-sample frame as stb does. `finish()`
drops an incomplete tail page instead of awaiting it; `flush()` mirrors
`stb_vorbis_flush_pushdata` (setup kept, window state reset via
`Vorbis::reset_stream`, resync at the next valid page). `info()` gives the
first link's rate/channels/bitrates/comment once headers parse. Concatenated
frames equal `decode()` bit-for-bit at any chunk size, chained links
included. Shorts: `float_to_short` is stb's fast magic-number conversion
(the C++ build never defines `STB_VORBIS_NO_FAST_SCALED_FLOAT`);
`convert_short_planar`/`_interleaved` apply stb's channel coercion
(mono = sum all, stereo = L/R position sums, otherwise copy + zero-pad),
`read_samples_short_interleaved` spans frames, `decode_memory_short` is
whole-buffer native-channel shorts. One deviation: stb's interleaved mono
asserts/stereo-writes into a 1-channel buffer; here it sums, per stb's docs
and planar path.

Pull (`PullDecoder`): `open_memory(bytes)` / `open_section(bytes, offset,
len)` (clamped to the slice, positions section-relative). First logical
link only, like stb pull (stops at its EOS — chained links are *not*
decoded, unlike [`crate::decode`]); the first packet is pumped empty at
open, so `get_frame_float` starts with real samples. Frames are decoded
eagerly (the input is whole-buffer by definition here) and reads run over a
cursor: `get_frame_float`, `get_samples_float[_interleaved]` (no coercion:
copy + zero-fill), `get_frame_short[_interleaved]` (whole frame, truncated
to the caller's max), `get_samples_short[_interleaved]` (spanning frames,
with coercion). `seek_frame(s)` lands on the frame containing `s`,
`seek(s)` on `s` exactly, `seek_start()` = `seek(0)`; past-end seeks return
false positioned at end (`seek(length)` itself succeeds at end).
`sample_offset()` is the next sample's absolute position;
`stream_length_in_samples()` is the first link's total (its last granule
for well-formed streams).

The id header's bitrate fields are kept too: signed LE at bytes 16..28 in
libvorbis `_vorbis_unpack_info` order (upper/nominal/lower, 0 = unset, no
validation), exposed as `bitrate_upper` / `bitrate_nominal` / `bitrate_lower`
on `Decoded` (first link, like `sample_rate`). Fixtures: `tone.ogg` nominal
77333, `mono.ogg` 45111, `floor0.ogg` all zero.

The comment header is kept, not discarded: `src/comment.rs` ports libvorbis'
`_vorbis_unpack_comment` (`info.c`) plus `vorbis_comment_add` / `add_tag` /
`query` / `query_count` (case-insensitive tag match, the `tag=` prefix must
fit inside the comment). `comment(bytes)` returns the first link's
`VorbisComment { vendor, comments }` without decoding audio; `decode` and
`decode_from` carry it on `Decoded::comment` (first link, like the sample
rate). Fields are raw bytes, as libvorbis' `char*` strings are.

## Behaviour kept from the C++ wrapper

- The whole input is scanned for Ogg pages; non-Ogg bytes (the RIFF header and
  trailing chunks of an Ogg-in-WAV file) are skipped. `decode` therefore works
  on both `.ogg` and Ogg-in-WAV without extracting the `data` chunk.
- The logical stream is the first page's serial number. Pages of other serials
  are ignored.
- Holes in the packet sequence are skipped (one `Hole` per gap).
- Decoding of a link ends at the first end-of-stream page, whatever its
  serial number.
- A following chained stream is decoded when it starts with Vorbis headers.
- Only mono and stereo streams are accepted; a later link with a different
  channel count stops decoding.
- `is_ogg_wav` matches FL's format tags `0x674F`, `0x6750`, `0x6751`.

The decoder keeps libvorbis' raw output, including its granule-position
bookkeeping: the first and last packets are trimmed from the granule positions,
a packet hole resets the count (so the next page granule re-establishes it), and
nothing else is trimmed. For `tone.ogg` this is 11025 samples, exactly the
granule. The same rule gives the C++ oracle's lengths for a bad CRC mid-stream,
a missing EOS page, a duplicate page, swapped pages and a same-serial chain
without EOS.

## Differences from the app's decoder (libvorbis)

The app links libvorbis; this crate ports stb_vorbis and fills its gaps from
the specification. Both implement the Vorbis specification, but:

- **Floor 0** is implemented here (stb_vorbis lacks it). The Bark-scale map,
  LSP synthesis and amplitude handling follow libvorbis' `floor0.c`/`lsp.c`.
  Covered by synthetic unit tests and by `tests/data/floor0.ogg`, whose output
  is compared with the libvorbis reference `floor0_lv.f32`.
- **End-of-stream length.** libvorbis does not emit the final overlap region,
  which needs the next packet's window; it trims the last packet to the granule
  position. This port applies the same trimming, so `tone.ogg` returns 11025
  samples per channel as the C++ oracle does. The common prefix is identical.
- **Floating point.** libvorbis uses its own optimised MDCT. Measured on
  `tone.ogg`: max absolute difference vs the C stb decoder is ~1.5e-5, and vs
  libvorbis ~3e-5 over the common prefix.

## Implementation notes

- Safe Rust only: no `unsafe`. Pointer arrays of the C code became `Vec`s and
  indices.
- The production IMDCT is a port of stb's optimised `inverse_mdct`
  (precomputed twiddles, bit-reversal and split loops), validated against an
  embedded golden vector produced by the C decoder. It is ~5x faster than the
  reference routine on a 1024-point block.
- `Mdct::inverse_naive` is a faithful port of stb's `inverse_mdct_naive`,
  which the C source keeps under `#if 0` and which is known-broken (its output
  does not match stb's own optimised transform). It is kept only as the
  workload for the timing comparison and must not be used as a correctness
  oracle.
- Seeking (`find_seek_page`) bisects the pages of the first link by granule
  position, backs up to a page that begins a packet, and `decode_from`
  discards samples up to the target. Alignment is recovered from the first
  known page granule rather than assumed, so it is exact even when starting
  mid-stream. Seeking currently covers the first link.
- Malformed input is bounded: codebook multiplicand tables, floor lists and
  residue classification data are size-checked, and all buffer accesses are
  range-checked. Truncated or corrupted files return `None`, never panic.

## Tests

`cargo test -p lynx-codecs-b`

- `src/ogg.rs`: page parsing, packet spanning pages, sequence holes, bad CRC.
- `src/mdct.rs`: `ilog`, `bit_reverse`, optimised MDCT vs the C golden vector,
  finite output, and a timing comparison with a documented bound
  (`n=1024`: reference ~63 ms, optimised ~11 ms for 200 blocks in debug).
- `src/vorbis.rs`: floor 0 Bark map, LSP/amplitude decoding, unused floor,
  curve application, codebook bit order.
- `src/comment.rs`: packet parsing (framing bit, length/count bounds as in
  libvorbis), add/add_tag, case-insensitive indexed query and query_count.
- `src/pushdata.rs`: `float_to_short` magic-number values (hand-worked),
  mono-sum / stereo-duplicate / 3-4ch position coercion, copy+zero fallback.
- `tests/decode.rs`: pushdata at chunk sizes 1..whole equals `decode()`
  exactly (stereo/mono/long/floor0/chained) with total consumed == input
  length, partial-input waiting, flush resync (first frame empty), short
  surfaces vs the float decode, garbage pushing.
- `tests/decode.rs`: the fixtures' real vendor/tag (`Lavf61.1.100` /
  `encoder=Lavc61.3.100 libvorbis`, empty on `floor0.ogg`) via `comment()`,
  `decode` and `decode_from`.
- `tests/decode.rs`: fixtures `tests/data/tone.ogg` (stereo),
  `mono.ogg`, `long.ogg` (3 s mono for seeking) and `floor0.ogg`, with f32
  references from the repository's stb_vorbis C decoder (`tone_stb.f32`,
  `mono_stb.f32`, `long_stb.f32`) and from libvorbis for floor 0
  (`floor0_lv.f32`). Checks metadata, per-channel length,
  PCM within 1e-3 (actual ~1.5e-5), Ogg-in-WAV, chained links, end-of-stream
  length == granule, seek points and seeked tails within tolerance, and that
  truncated/corrupted/garbage input never panics. Malformed streams are checked
  against the C++ oracle's lengths: bad CRC mid-stream, missing EOS, duplicate
  page, swapped pages and same-serial chain without EOS.

The fixtures were generated with ffmpeg (libvorbis encoder) from sine waves;
the reference PCM was produced by compiling
`third_party/stb_vorbis/stb_vorbis.c`.
