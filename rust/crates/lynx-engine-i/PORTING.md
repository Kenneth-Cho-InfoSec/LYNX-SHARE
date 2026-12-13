# lynx-engine-i porting notes

This crate is now a thin facade: its earlier draft copies of the video modules were replaced by
re-exports of the canonical ports in `lynx-core-j` (dependency added), plus the `src/engine`
media module re-exported from `lynx-engine-host`. No stubs, no `todo!()`.

## Re-exported from `lynx-core-j`

- `dialogue_align` (`src/core/DialogueAlign.{h,cpp}`): shim module re-exporting
  `lynx_core_j::dialogue_align::*` (`align`, `warp`, `features`, `Map`, `Options`,
  `HOP_SECONDS`). The draft copy was byte-identical to the canonical one.
- `video_player` (`src/core/VideoPlayer.{h,cpp}`): shim module re-exporting
  `lynx_core_j::video_player::*` (`Settings` + FL state, `Info` / `parse_ffmpeg_report`,
  `Clock`, `AudioTrack` / `AudioProvider`, `publish_tempo`, `VideoInstrument`, time-display
  helpers). Draft-era paths kept working: `video_player::TempoMap` (now `lynx_core_j::tempo_map`)
  and the lowercase `video_player::td::*` constants.
- Also re-exported at the crate root: `adr_cycle`, `tempo_map`, `video_media` (incl. the
  ffmpeg/native/system decoders), `video_media_os`, `video_player_view`, `video_tracks`.

## Remaining `src/engine` files in this batch

`src/engine` has exactly one `Video*`/`Media*`/`Decoder*` file: `MediaPack.{h,cpp}`. It is
already ported in `lynx-engine-host/src/media_pack.rs`, so it is re-exported here
(`lynx_engine_i::media_pack`, dependency on `lynx-engine-host`) rather than copied again.

## Tests

`cargo test -p lynx-engine-i` -> 3 passing (the canonical suites live in `lynx-core-j`,
43 tests, covering the same `VideoPlayer165Tests.inc` / `Video174dTests.inc` cases):

- `video_player_state_round_trips_through_the_reexport` (state round-trip, `td` aliases,
  `TempoMap` ticks/seconds inverse)
- `dialogue_align_reexport_aligns_identical_signals`
- `media_pack_reexport_reads_a_wav_layout`

Downstream callers of the old paths (`lynx-ui-o`'s `missing_files`, `lynx-ui-p`'s ADR align)
compile and pass against the re-exports unchanged.

## Boundaries (unchanged from the draft)

- Sound-track decode is the `AudioProvider` the UI installs; picture decoding is behind
  `video_media`'s traits in `lynx-core-j`. Neither is duplicated here.
- Draft-only API spellings that the canonical port dropped (`Settings::loop_`,
  `make_instrument() -> VideoInstrument`, `set_audio_provider(Option<AudioProvider>)` as a
  concrete type) are not shimmed; the canonical names are `looping`,
  `make_instrument() -> Box<VideoInstrument>`, and `Option<Arc<dyn AudioProvider>>`.
