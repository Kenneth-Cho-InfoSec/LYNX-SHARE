# lynx-xmp porting notes

Source: `third_party/libxmp-lite` 4.7.4 (MIT), the `LIBXMP_CORE_PLAYER` build.
This crate is a from-scratch Rust translation of the parts the LYNX tools and the
module importer use.

## Files ported

| C | Rust | Contents |
| --- | --- | --- |
| `src/period.c` | `src/period.rs` | note/period conversion (Amiga and linear), period-to-note, mixer step |
| `src/loaders/mod_load.c` | `src/loaders/mod.rs` | ProTracker / FastTracker `?CHN` loader |
| `src/loaders/xm_load.c` | `src/loaders/xm.rs` | FastTracker 2 loader (patterns, instruments, envelopes, delta samples) |
| `src/loaders/s3m_load.c` | `src/loaders/s3m.rs` | Scream Tracker 3 loader |
| `src/loaders/it_load.c` | `src/loaders/it.rs` | Impulse Tracker loader |
| `src/loaders/itsex.c` | `src/loaders/it.rs` | IT 2.14/2.15 compressed sample unpacker |
| `src/player.c`, `src/read_event.c`, `src/effects.c`, `src/flow.c` | `src/player.rs` | order/pattern flow, row/tick timing, effects, envelopes, channel state |
| `src/mixer.c`, `src/mix_all.c`, `src/smix.c` | `src/mixer.rs` | sample interpolation, loops, volume/pan, stereo mix |

The C data structures (`xmp_module`, `xmp_pattern`, `xmp_event`, `xmp_instrument`,
`xmp_sample`, `xmp_envelope`) are `src/module.rs`.

## Public API

`Context` mirrors the `xmp_context` calls used by `tools/modrender.cpp`:

- `Context::create()`
- `load_module(path)` / `load_module_from_memory(bytes)`
- `start_player(rate, flags)`
- `play_frame()`
- `get_frame_info()` -> `FrameInfo { pos, row, frame, speed, bpm, loop_count, buffer, buffer_size, total_time }`
- `seek(pos)`
- `set_player(XMP_PLAYER_MIX | XMP_PLAYER_INTERP, value)`
- `end_player()`, `release_module()`, `free()`

`XMP_INTERP_NEAREST/LINEAR/SPLINE` and the error/state constants are exported at
the crate root. End-of-module is reported through `FrameInfo::loop_count`
(the same signal `modrender` uses).

## What is faithful

- The four loaders' header, order, pattern, instrument, envelope and sample
  layouts, including XM pattern packing, S3M packed patterns, IT pattern masks
  with the per-channel last-event fields, IT compressed samples, stereo sample
  downmix and signed/unsigned conversion.
- libxmp's period model: Amiga (`PERIOD_BASE / 2^(d/12)`) and linear
  (`(240 - d) * 16`) periods for effects, with the mixer period derived the way
  `libxmp_note_to_period_mix` does. Sample tuning (`c2spd`, XM relative note and
  finetune, MOD finetune) is folded into the sample's C-5 speed, which is
  mathematically equivalent for the mixer step `428 * c5spd / (rate * period)`.
- Tick timing: `rate * 2.5 / bpm` samples per tick, speed ticks per row,
  pattern break/jump, pattern delay, pattern loops, note delay/cut.
- Effects: arpeggio, porta up/down/to, vibrato, vibrato+vol, tremolo,
  volume slide, position jump, set volume, pattern break, extended effects
  (fine porta, loop, pan, retrig, fine volume, note cut/delay, pattern delay),
  set speed/tempo; S3M/IT A-Z speed/jump/break/slides/porta/vibrato/tremor/
  arpeggio/tone+vol/offset/retrig/tremolo/special/tempo/global volume/pan.
  IT/S3M channel volume (M) and channel-volume slide (N) use the separate
  channel-volume state. Panbrello (Y) and pan envelopes are applied.
- Mixer: nearest, linear and 4-point cubic-spline interpolation (libxmp's
  quantised LUT), forward and bidirectional loops, integer anticlick volume
  ramp over `tick/8` samples plus a squared discharge tail, 16-bit stereo output.

## Remaining / approximate

- IT-specific voice features (NNA/DCT/DCA, filters, pitch envelopes,
  surround) and Amiga/Paula filters are not ported. Filter state is wired to
  the mixer but not driven by IT envelopes/effects yet.
- IT instrument version 1 headers are not decoded (files fall back to sample
  mode mapping); OPL2 instruments are kept as empty slots.
- The mixer mixes each channel independently into f32 buffers; libxmp uses
  integer accumulators and a voice pool with real anti-click state.

## Tests

`tests/render.rs`: MOD length / RMS / determinism / rate scaling, and a
cross-language parity test that compiles `tools/modrender.cpp` against
`build-cpp/liblibxmp_lite.a` when it exists and compares the render length and
normalised waveform correlation (> 0.9).

`tests/formats.rs`: valid MOD/XM/S3M/IT fixtures (ported from
`tests/Tracker190nwTests.inc`) load and produce sound, all interpolation modes
work, `seek` moves the order, and truncated/corrupted files never panic.
