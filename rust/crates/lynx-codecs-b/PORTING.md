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
| libvorbis `_vorbis_pack_info` / `_vorbis_pack_comment` (`info.c`, encode side) | `IdHeader::pack` in `src/vorbis.rs`, `VorbisComment::pack` in `src/comment.rs` |

The public API is `is_ogg_wav`, `is_ogg_stream`, `decode`, plus the seeking
helpers `find_seek_page` and `decode_from`. `decode` returns a
`Decoded { sample_rate, channels, data }` with one `Vec<f32>` per channel.

Pushdata (`PushDecoder`): bytes are buffered internally (`push` in any
chunking, partial pages held unconsumed); `open_pushdata(bytes)` mirrors
stb's open: it drives the header parse and returns the decoder plus the
consumed count (offset just past the setup packet), or the stb error —
`NeedMoreData` when the block ends before the headers complete (retry
with a larger block, as stb's contract requires), else the header
packet's code. The whole block stays buffered, so bytes past the
consumed count decode without re-feeding. `decode_frame` returns
`(consumed, Option<PushFrame>)` — consumed counts garbage scanned + pages
delivered during the call, `None` frame means need-more/finished, and the
first packet of a link returns a 0-sample frame as stb does. `finish()`
drops an incomplete tail page instead of awaiting it; `flush()` mirrors
`stb_vorbis_flush_pushdata` (setup kept, window state reset via
`Vorbis::reset_stream`, resync at the next valid page). `info()` gives the
first link's rate/channels/bitrates/comment once headers parse, plus stb
`get_info`'s `max_frame_size` (`blocksize_1 >> 1`) and
`temp_memory_required` (stb's pure formula over the setup data:
`max(blocksize_1 * 2, channels * (ptr + max_part_read * ptr))` with
begin/end clamped to `blocksize_1/2`), `setup_memory_required` (the
8-rounded sum of stb's `setup_malloc` sizes over the comment,
codebooks, floors, residues, mappings, decode buffers, MDCT tables
and the `stb_vorbis` state struct, with the C struct sizes reproduced
from their field layouts at the host pointer size — sizes verified
against the compiled C `sizeof`s on LP64) and
`setup_temp_memory_required` (the max of stb's two recorded
setup-temp sites: a sparse codebook converted to dense records its
entry count, a book left sparse records
`entries + 8 * sorted_entries`). Nothing here sizes a caller buffer;
the fields are carried for `get_info` parity with the C decoder.
`sample_offset()` is
`stb_vorbis_get_sample_offset` in push mode: `None` before the first audio
frame and after a flush until resync delivers again, then the samples
delivered since the current link's setup (restarting per link; stb
re-anchors at absolute granule positions after a flush, this port counts
delivery since the flush instead). `get_error()` (both decoders) returns
and clears the last stb error (`StbError`, the `STBVorbisError` values):
header failures carry stb's codes (id packet → `InvalidFirstPage` /
`TooManyChannels` past 16 / blocksize → `InvalidSetup`; comment and setup
packets → `InvalidSetup`; a hole in the headers → `InvalidStream`; input
ending mid-headers in pull mode → `UnexpectedEof`), and a pull seek past
the stream length sets `SeekInvalid`. `PullDecoder::try_open_memory` /
`try_open_section` return that error instead of `None`. Concatenated
frames equal `decode()` bit-for-bit at any chunk size, chained links
included. Shorts: `float_to_short` is stb's fast magic-number conversion
(the C++ build never defines `STB_VORBIS_NO_FAST_SCALED_FLOAT`);
`convert_short_planar`/`_interleaved` apply stb's channel coercion
(mono = sum all, stereo = L/R position sums, otherwise copy + zero-pad),
`read_samples_short_interleaved` spans frames, `decode_memory_short` is
whole-buffer native-channel shorts (first link only, like stb's
pull-based `decode_memory`). Push-mode calls to the pull-only
`stream_length_*` / `seek*` surface fail with `InvalidApiMixing`, as
stb's guards do. One deviation: stb's interleaved mono
asserts/stereo-writes into a 1-channel buffer; here it sums, per stb's docs
and planar path.

Pull (`PullDecoder`): `open_memory(bytes)` / `open_section(bytes, offset,
len)` (clamped to the slice, positions section-relative) /
`try_open_filename(path)` (whole-file read; `FileOpenFailure` when the
path cannot be read, as stb's `fopen` failure) plus
`decode_filename_short(path)` (`stb_vorbis_decode_filename`;
channels/rate/shorts, specific `StbError` instead of stb's -1). First logical
link only, like stb pull (stops at its EOS — chained links are *not*
decoded, unlike [`crate::decode`]); the first packet is pumped empty at
open, so `get_frame_float` starts with real samples. Frames are decoded
eagerly (the input is whole-buffer by definition here) and reads run over a
cursor: `get_frame_float`, `get_samples_float[_interleaved]` (no coercion:
copy + zero-fill), `get_frame_short[_interleaved]` (whole frame, truncated
to the caller's max), `get_samples_short[_interleaved]` (spanning frames,
with coercion). `seek_frame(s)` lands on the frame containing `s`
(`seek_frame(length)` lands on the last frame, as stb's linear search
does), `seek(s)` on `s` exactly; failed seeks — past the length
(`SeekInvalid`) or with no known length (`SeekWithoutLength`) — return
false with the cursor untouched, as stb's early returns do.
`seek_start()` rewinds to the pumped first packet without consulting
the length (false, and no error set, when there is no audio packet).
`sample_offset()` is the next sample's absolute position;
`stream_length_in_samples()` is stb's granule length: the first link's
EOS-page granule (saturating to `0xfffffffe` above 32 bits), 0 with
`CantFindLastPage` set on the first computation when no such granule
can be found, and the decoded total only insofar as the two agree on
well-formed streams. `file_offset()` is stb's `get_file_offset` over
the slice (section-relative for `open_section`): the byte offset just
past the last packet the cursor consumed — at open, the first audio
packet stb pumps; `seek_frame` leaves it past the pumped previous
packet, `seek` past the landed frame's packet. Packet end offsets are
tracked in the Ogg layer (`StreamState::last_packet_end`). Push mode
returns 0, as stb's push mode does.

The id header's bitrate fields are kept too: signed LE at bytes 16..28 in
libvorbis `_vorbis_unpack_info` order (upper/nominal/lower, 0 = unset, no
validation), exposed as `bitrate_upper` / `bitrate_nominal` / `bitrate_lower`
on `Decoded` (first link, like `sample_rate`). Fixtures: `tone.ogg` nominal
77333, `mono.ogg` 45111, `floor0.ogg` all zero.

The comment header is kept, not discarded: `src/comment.rs` ports libvorbis'
`_vorbis_unpack_comment` (`info.c`) plus `vorbis_comment_add` / `add_tag` /
`query` / `query_count` (case-insensitive tag match, the `tag=` prefix must
fit inside the comment) and `_vorbis_pack_comment` as `VorbisComment::pack`
(comment packet bytes; like libvorbis encode, the vendor written is always
`ENCODE_VENDOR_STRING`, not the parsed vendor). `comment(bytes)` returns the first link's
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

- `src/ogg.rs`: page parsing, packet spanning pages, sequence holes, bad CRC,
  per-packet end offsets.
- `src/mdct.rs`: `ilog`, `bit_reverse`, optimised MDCT vs the C golden vector,
  finite output, and a timing comparison with a documented bound
  (`n=1024`: reference ~63 ms, optimised ~11 ms for 200 blocks in debug).
- `src/vorbis.rs`: floor 0 Bark map, LSP/amplitude decoding, unused floor,
  floor 0 pack/parse round trip, curve application, codebook bit order,
  `temp_memory_required` formula (both branches, clamping, no residues),
  `IdHeader::pack` layout, round trip, and `OV_EFAULT` preconditions.
- `src/vorbis.rs`: the whole setup packet reassembled from parsed state is
  byte-identical to the encoder's packet for `tone.ogg`, `mono.ogg` and
  `floor0.ogg` (floor 0 and floor 1).
- `tests/decode.rs`: repacked id headers byte-identical to the fixtures'
  raw id packets.
- `src/comment.rs`: packet parsing (framing bit, length/count bounds as in
  libvorbis), add/add_tag, case-insensitive indexed query and query_count,
  `pack` byte layout (hand-derived) and pack/parse round trip.
- `tests/decode.rs`: packed comment packet vs the fixtures' raw comment
  packets — identical after the vendor field, vendor replaced by
  `ENCODE_VENDOR_STRING`.
- `src/pushdata.rs`: `float_to_short` magic-number values (hand-worked),
  mono-sum / stereo-duplicate / 3-4ch position coercion, copy+zero fallback.
- `tests/decode.rs`: `PushInfo::max_frame_size` vs each fixture's id-header
  blocksize byte (stb `get_info`), `temp_memory_required` = 2048 on all
  fixtures (blocksize_1 1024 → imdct branch),
- `tests/decode.rs`: `setup_memory_required` / `setup_temp_memory_required`
  vs the compiled C decoder's `stb_vorbis_get_info` on the fixtures
  (tone 148040/7209, mono & long 169600/128; floor0 has no C oracle —
  stb refuses it — so push/pull agreement only), plus `src/vorbis.rs`
  unit tests for the C struct sizes, the 8-rounding and the two
  sparse-codebook temp branches,
- `tests/decode.rs`: `open_pushdata` consumed count vs setup packet end,
  truncated blocks → `NeedMoreData`, invalid headers → stb codes, frames
  after open equal whole-buffer decode; push `sample_offset` tracking delivered
  samples, invalid after flush, restarting at a chained link.
- `tests/decode.rs`: pull `file_offset` vs packet end offsets derived from
  the fixture page/segment layout (open pump, frame reads, seek_frame/seek,
  section-relative), push `file_offset` = 0.
- `tests/decode.rs`: push `stream_length_*`/`seek*` ->
  `InvalidApiMixing`; pull `try_open_filename` / `decode_filename_short`
  (fixture equality with `decode_memory_short`, `FileOpenFailure` on a
  missing path, header error on a readable garbage file);
  `decode_memory_short` first-link-only on chained input.
- `tests/decode.rs`: pull granule `stream_length_in_samples` and seek
  errors vs the compiled C decoder (seek_frame(length) on the last
  frame, `SeekInvalid` past the end with the cursor kept,
  `CantFindLastPage`/`SeekWithoutLength` on headers-only and
  granule=-1 streams, `seek_start` without a length); skeleton
  first packet (`fishead\0`, 64 bytes) -> `OggSkeletonNotSupported`
  in both pull and push opens.
- `tests/decode.rs`: `StbError` codes vs the C enum; pull `try_open_*`
  header failures (truncated, channel count 0/17, blocksize logs, framing
  bit, packet types, comment framing, setup type) mapped to stb's codes;
  push/pull `get_error` clearing; pull seek-past-end → `SeekInvalid`.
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
