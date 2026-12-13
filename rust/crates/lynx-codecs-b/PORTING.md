# lynx-codecs-b: Ogg Vorbis decoding

Port of the Ogg Vorbis loader in `src/core/OggVorbis.{h,cpp}` and its decoder.

## What is ported

| C source | Rust |
| --- | --- |
| `src/core/OggVorbis.cpp` (`isOggWav`, `isOggStream`, `decode`, page loop, chained links, channel limit) | `src/lib.rs` |
| libogg `ogg_sync_pageout` / `ogg_stream_pagein` / `ogg_stream_packetout` (as used by the wrapper) | `src/ogg.rs` |
| `third_party/stb_vorbis/stb_vorbis.c` (setup, codebooks, floor 1, residues, coupling, MDCT, windowing) | `src/vorbis.rs` |
| stb's optimised `inverse_mdct` and twiddle/window/bit-reversal tables | `src/mdct.rs` |
| Floor 0 (`floor0`/`lsp` from the Vorbis spec, as implemented by libvorbis) | `src/vorbis.rs` |

The public API is `is_ogg_wav`, `is_ogg_stream`, `decode`, plus the seeking
helpers `find_seek_page` and `decode_from`. `decode` returns a
`Decoded { sample_rate, channels, data }` with one `Vec<f32>` per channel.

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

Every link's samples are trimmed to that link's final granule position
(samples per channel). For `tone.ogg` this is 11025 samples, exactly the
granule.

## Differences from the app's decoder (libvorbis)

The app links libvorbis; this crate ports stb_vorbis and fills its gaps from
the specification. Both implement the Vorbis specification, but:

- **Floor 0** is implemented here (stb_vorbis lacks it). The Bark-scale map,
  LSP synthesis and amplitude handling follow libvorbis' `floor0.c`/`lsp.c`.
  No encoder available here emits floor 0, so it is covered by synthetic unit
  tests rather than an encoded fixture.
- **End-of-stream length.** libvorbis does not emit the final overlap region,
  which needs the next packet's window. The libvorbis decoder (via ffmpeg)
  returns 10769 samples per channel for `tone.ogg` where the granule says
  11025; this port trims to the granule and returns 11025, matching stb_vorbis
  and the stream's declared length. The common prefix is identical.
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
- `tests/decode.rs`: fixtures `tests/data/tone.ogg` (stereo),
  `mono.ogg`, and `long.ogg` (3 s mono for seeking), with f32 references from
  the repository's stb_vorbis C decoder. Checks metadata, per-channel length,
  PCM within 1e-3 (actual ~1.5e-5), Ogg-in-WAV, chained links, end-of-stream
  length == granule, seek points and seeked tails within tolerance, and that
  truncated/corrupted/garbage input never panics.

The fixtures were generated with ffmpeg (libvorbis encoder) from sine waves;
the reference PCM was produced by compiling
`third_party/stb_vorbis/stb_vorbis.c`.
