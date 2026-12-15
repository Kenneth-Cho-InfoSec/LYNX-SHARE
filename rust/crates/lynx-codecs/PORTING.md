# lynx-codecs porting notes

## MP3 (`core/Mp3Decoder.{h,cpp}` + `third_party/minimp3`) — ported

| C++ / C | Rust |
|---|---|
| `core/Mp3Decoder.cpp` | `src/mp3decoder.rs` |
| `third_party/minimp3/minimp3.h` | `src/minimp3/core.rs` |
| `third_party/minimp3/minimp3_ex.h` (in-memory helpers: ID3 skipping, Xing check, `detect_buf`/`iterate_buf`/`load_buf`, the `_cb` streaming twins over a `DecIo` trait, `ex_open_buf`/`ex_open_cb`/`ex_seek` with frame index + reservoir prefill, and stdio file wrappers over whole-file reads; Windows `_w` variants ported pure-parts-first: `wide_path_to_path` UTF-16LE conversion (all platforms, tested) + `#[cfg(windows)]` entry points over whole-file reads) | `src/minimp3/ex.rs` |
| numeric tables in `minimp3.h` | `src/minimp3/tables.rs` (transcribed mechanically from the C source) |

What is covered: the layer III decoder (bit reservoir, Huffman tables and count1
region, scalefactors, intensity/MS stereo, reorder, antialias, IMDCT 36/12,
synthesis filterbank, free-format frame search), the Xing/Info + LAME/Lavc
header check, ID3v2/ID3v1 skipping, and the wrapper's `looksLikeMp3`, `decode`
(both `Timing::flStudio` and `Timing::gapless`) and `decodeReference`
(`mp3dec_load_buf`, gapless).

Bit-exactness: the Rust output was compared sample by sample against the C++
wrapper built with the vendored minimp3 on x86-64. The C SIMD synthesis path
associates `t[3][i] + t[3][i+1]` before adding `t[2][i]` in the DCT output stage,
while the scalar path adds left to right; the Rust port follows the SIMD
association because that is what the production x86-64 build does. Hash
comparisons of the DCT, IMDCT (every block type at the `n_long_bands` bounds
0/16/32), synthesis, Huffman decode and side-info parse against the C build are
in the unit tests.

MPEG audio layers I and II (minimp3's `L12_*` path) are ported too:
subband-allocation tables, bit allocation, layer I/II scalefactors, the
granule dequantizer and the 384-sample scalefactor application, so
`mp3dec_decode_frame` decodes them like the C decoder. Fixtures: MPEG-1 layer
II stereo (192 kbps), layer II mono at 22.05 kHz, and a layer I frame
(no layer I encoder is available here, so that fixture is a hand-built valid
frame; its expected PCM hash is the C decoder's).

Tests (`cargo test -p lynx-codecs`): fixture cases (CBR, VBR, mono, MPEG-2,
MPEG-2.5, free format, with and without Xing/LAME header) assert the C
decoder's PCM hashes for FL timing and gapless, the gapless/`decodeReference`
bit-exact match, the header/delay/padding bookkeeping, ID3v2 + junk + APEv2 +
ID3v1 wrapping, cut files, and garbage/other-format rejection. The ex helpers
also have direct C-derived edge tests: ID3v1 + "TAG+" + APEv2-left-alone
skipping, ID3v2 synch-safe size / footer flag / bad-byte refusal, and the
Xing/Info check's frames flag, LAME delay/padding and too-short frame.
Fixtures live in `tests/fixtures/`.

## FLAC (`dr_flac.h` is vendored under ysfx; no Rust FLAC crate) — ported

`src/flac.rs` is a spec-compliant native FLAC decoder written from the format
specification (no crate was available in the offline workspace). It also
unwraps Ogg-encapsulated FLAC (RFC 5334: Ogg pages and lacing to packets, the
`0x7F "FLAC"` mapping header with its header count, then the native stream):

- metadata blocks and `STREAMINFO` (rate, channels, bits, total samples, MD5);
- frame headers (blocking strategy, UTF-8 frame/sample number, block size /
  sample rate / sample size codes, channel assignment), header CRC-8 and
  frame CRC-16;
- subframes: constant, verbatim, fixed predictor orders 0–4, LPC orders 1–32
  (with negative shifts rejected as dr_flac does), wasted bits;
- Rice and Rice2 residual partitions, partition-order validation (an order
  above 8 is refused, as dr_flac/spec require), escape partitions with raw
  residual bits;
- stereo decorrelation (left/side, right/side, mid/side);
- the STREAMINFO MD5 (implemented here, checked against RFC 1321 vectors).

API: `Audio { sample_rate, channels, bits_per_sample, samples: Vec<Vec<i32>>, md5_verified }`
from `decode`, and `decode_f32` normalized to −1..1.

Tests: exact integer PCM hashes against the vendored C dr_flac decoder for
16-bit stereo at compression levels 0/5/12, 16-bit mono and 24-bit mono; float
normalization; MD5 mismatch rejection; truncation/corruption never panics; and
metadata/count edges checked with dr_flac as the oracle (a padding block is
skipped, total samples 0 decodes to the end, a zero MD5 is unknown not a
mismatch, trailing tags are ignored, a zero sample rate and metadata type 127
are refused). Further direct tests: every subframe type with and without
wasted bits (constant, verbatim, fixed orders 0/1, LPC order 1) and their
refusals, UTF-8 frame numbers (1–7 bytes, malformed), and SEEKTABLE /
APPLICATION / CUE SHEET / unknown metadata blocks skipped like dr_flac.
ID3v2 tags before the stream are skipped like dr_flac's open (synch-safe
size, +10 for a footer flag, in a loop), the first metadata block must be a
34-byte STREAMINFO in strict mode, and frame headers resync like dr_flac's:
junk between frames and frames with an invalid header or CRC-8 are skipped
by searching for the next sync code, while a damaged frame whose header was
valid (channel-count mismatch, subframe error, CRC-16) still fails the
decode. Frame header code 1/2/6/7/8 and sample-rate codes 0/9/12/13/14 are exercised
with mono, independent stereo and the three stereo decorrelation assignments
(8/9/10); Rice parameters 0–2, the escape code, partition orders and their
refusals are tested directly. Every bit depth dr_flac takes (8/12/16/20/24/32)
decodes for 1, 2 and 8 channels; sample size codes 3 and 7 are refused as
reserved, and so is a frame whose channel count disagrees with STREAMINFO.
Ogg-encapsulated FLAC is built from the native fixture and decodes like it
(dr_flac gives the same PCM); Ogg Vorbis, a corrupted mapping header and cut
files are refused without panicking.

## Rolling audio log (`core/RollingAudioLog.{h,cpp}`) — ported

`src/rolling_audio_log.rs` ports the Audio logger's in-memory ring: the
control-side enable / length / rate changes, `dump` (oldest first, exact zero
ends trimmed, empty when nothing is above the silence level), the
silence-hold rule, and the audio-thread `push` with its spill buffer while a
dump or resize holds the ring. The C++ lock-free handshake is reproduced with
the same `seq_cst` flags; the ring lives in an `UnsafeCell` whose exclusive
access is guaranteed by that handshake (documented in the module).

Tests derived from `tests/Logger181bTests.inc`: memory per length, off / no
rate, tap position, wrap order, silence hold, resize keeping the newest audio,
and the two concurrent writer / control thread cases.

## Dispatch (`src/audio.rs`)

`detect` picks FLAC / WavPack / Ogg Vorbis (plain or Ogg-in-WAV) / MP3 by
signature, and `decode` returns a common `DecodedAudio { sample_rate, channels }`.
The application-side dispatch (`lynx-engine-e`'s `decode_by_extension`) lives in
another crate and still needs its FLAC branch added there.

## WavPack (`core/WavPack.{h,cpp}`) — ported

`src/wavpack.rs` ports the wrapper on top of `lynx-codecs-c` (the parallel pure
Rust port of the vendored official WavPack decoder, added as a path
dependency). The Rust module keeps the wrapper's semantics exactly:

- `DecodedAudio { channels: Vec<Vec<f32>>, sample_rate: f64 }` (planar, −1..1);
- `wvpk` magic and a minimum size required;
- `OPEN_NORMALIZE | OPEN_2CH_MAX`, 1..=2 channels, positive sample count up to
  2^31, sample rate ≥ 1000, 1..=32 bits;
- integers scaled by `1/2^(bits-1)`, float data reinterpreted bit-for-bit,
  non-finite samples replaced by zero, channels truncated to the decoded count;
- the wrapper's in-memory stream callbacks as `MemoryReader` (`read_bytes`,
  `get_pos`, clamped `set_pos_abs`/`set_pos_rel` with the stdio `SEEK_*`
  values, `push_back_byte` stepping one byte back and returning `EOF` at 0,
  `get_length`, `can_seek`), ported callback for callback including the
  pushed-byte quirk (the byte is not stored; the next read re-reads data).
  `lynx-codecs-c` reads the slice directly, so this is the reader logic as
  its own tested unit rather than part of `decode_wavpack`.

Tests: exact PCM against `wvunpack --raw` references for 16-bit stereo/mono,
24-bit, 32-bit float and hybrid-lossy fixtures; invalid input; truncation and
corruption never panic. Fixtures are in `tests/fixtures/`.

## Ogg Vorbis (`core/OggVorbis.{h,cpp}`) — ported

`src/oggvorbis.rs` ports the wrapper on top of `lynx-codecs-b` (the parallel
pure Rust Vorbis decoder, path dependency). It keeps the C++ API and semantics:

- `is_ogg_wav` scans RIFF chunks and accepts FL's Ogg Vorbis format tags
  `0x674F`, `0x6750`, `0x6751` (bounded: a bogus chunk size cannot loop);
- `is_ogg_stream` checks the `OggS` capture pattern;
- `length_hint` ports `lengthHint`: the last Ogg page's granule position
  (0 for −1 or > 24 h at 384 kHz), with the C++ scan bounds (starts at
  `len - 27` pre-decremented, first match from the end wins);
- `decode` returns `Decoded { sample_rate, channels, data }`, only mono/stereo,
  and the underlying decoder implements the same full-file page scan, serial
  selection, hole skipping, first-EOS end and chained-stream behaviour as the
  C++ wrapper.

Tests: metadata/length, PCM within the documented 1e-3 absolute tolerance of
the C stb_vorbis reference (the Rust decoder uses the reference MDCT), Ogg-in-WAV
extraction for all three FL tags with identical PCM to the plain stream,
non-Ogg WAV tags, malformed/truncated input never panics, and the `isOggWav`
chunk walk's edges (fmt after odd-sized chunks, a fmt too short for its tag, a
lying fmt size, a bogus huge chunk size, no fmt, non-RIFF/WAVE).

## Workspace

`crates/lynx-codecs` depends on `crates/lynx-codecs-b` (Vorbis) and
`crates/lynx-codecs-c` (WavPack); no other crate's files are modified.

## MP3 Encoder diagnostics (`core/Mp3Encoder.{h,cpp}`) — pure logic ported

`src/mp3encoder.rs` ports the pure-logic parts of `core/Mp3Encoder.{h,cpp}`:
`Mp3Scan`, `scan_mp3` (ID3v2 synch-safe tag skipping + MPEG-1 Layer III frame
header scan for frame count, constant/mixed bitrate, sample rate, and
channels), `plain_ascii`, and the decisions `Mp3Encoder::open` makes before
calling LAME — `encoder_config`/`EncoderConfig` (channels normalised to
`1` only for exactly one input channel, else `2`, and `mode`
`Mono`/`JointStereo` from that; quality 2; VBR tag off;
each ID3 title/artist field kept only when non-empty plain ASCII, judged
individually, with `writes_id3` when either survives), `open_encoder`
(`open`'s control flow over caller-supplied `lame_init`/`lame_init_params`
closures, with the two `open` error strings), and the
`encode`/`finish` output-room sizing and bookkeeping
(`encode_capacity`, `finish_capacity`, `encode_output`, `finish_output`,
and `encode_block`/`EncoderConfig::right_channel`, which make `encode`'s
mono choice `channels == 1 ? left : right`: the LAME call is the caller's
closure; a negative count keeps none of the room).
The `Mp3Encoder` class itself wraps `libmp3lame`
(`third_party/lame`) and is not ported in this pure-Rust crate; whether LAME
accepts a rate/kbps pair (`lame_init_params`) is therefore not decided here
either.

## Test count

`cargo test -p lynx-codecs`: **96 unit tests, all passing** (0 failed, 0
ignored); doc-tests: 0.
