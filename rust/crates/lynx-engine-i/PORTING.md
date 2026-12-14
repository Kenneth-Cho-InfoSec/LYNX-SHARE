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

## Ported in this crate

- `tempo_markers` (`src/core/TempoMarkers.h`, rounded 190hq B11): the whole header ported from
  the source, no stubs. `Mark`, `automation_index`, `clip_of` / `clip_of_mut`, `list`,
  `start_tempo`, `detail::{clamp_tempo,fit_clip,set_segment,sort_points}`, `ensure`, `add`,
  `valid`, `set_tempo`, `set_start_tempo`, `set_glide`, `move_marker`, `remove`, `near` and
  `tempo_text`. It uses `lynx-core`'s `Song`, `Clip`, `Automation`, `flcurve`, `tempomap` and
  `playlistops::trackmodes::first_free_track`. The second and third C++ cases of
  `tests/TempoMarkers190hqTests.inc` need `RackRenderer` / `RackState` and are out of this
  crate's logic-only scope; the first case is ported exactly, and the header's other logic
  (glide segments, clip fit, nearest marker, tempo text, move/remove edges) has focused tests.

- `smart_tempo` (`src/core/SmartTempo.h`, round 190pf): the whole header, no stubs. `Options`,
  `Analysis` (`ok`), `detail::track` (Ellis' dynamic-programming beat tracker), `analyse`, `Map`
  (`of`, `seconds`, `tick_at`), `blocked_by`, `Plan`, `offset_seconds`, `smoothed`, `plan` and
  `apply`. It reuses the workspace's existing ports instead of copying them: tempo detection and
  the onset curve from `lynx-engine-g::tempo_detect`, attack detection from
  `lynx-engine::time_stretch::detect_attacks`, the tempo map from `lynx-core::song::tempomap`,
  and this crate's `tempo_markers` for the markers it writes.

- `preview_tempo` (`src/core/PreviewTempo.h`, round 190aq): the whole header, no stubs.
  `Source`, `Found`, the limits, `explicit_name_tempo`, `bare_name_tempo`, `off_beat`,
  `name_tempo`, `quick`, `worth_detecting`, `detect` (through
  `lynx-engine-g::tempo_detect`), `find`, `stretch_ratio` and `samples_to_next_beat`. It uses
  `lynx-engine`'s `SampleData` and `lynx-engine-g`'s `auto_warp::bpm_in_name` instead of
  copying them.

- `tempo_dialog` (`src/core/TempoDialog.h`, round 190ey): the whole header, no stubs.
  `Choice`, `Button`, `RANGES`, `bpm_text`, `buttons`, `beats_at`, plus the dialog actions the
  UI drives: `title`, `Outcome`, `outcome`, `DialogState` (`press`), `WindowAction`,
  `window_action`, `WindowState` (`open`, `apply`, `commit_typing`), `range_options` and
  `detect_range` (through `lynx-engine-g::tempo_detect`).

- `dvs` (`src/core/Dvs.{h,cpp}`, round 167c): the whole decoder, no stubs. `COMBO_COUNT`,
  `state_of_combo` / `combo_of_state` / `combo_name`, `Format` with the five sine-and-amplitude
  formats (Serato Mk2 A/B, Serato CD, Traktor Mk1 A/B), `format` / `supported`, `next_state` (the
  LFSR step), `warm` (the sorted position tables, built in the background, shared for the program's
  life) and `Decoder` (the hysteresis zero crossings, the direction rule, the loud/quiet peak bits,
  the speed tracker and the register lock). Traktor Mk2 and Timecode CD stay unsupported, as in the
  C++ (`supported` says so, the decoder reports no signal). The Fruity Scratcher engine that
  consumes it (`src/core/Scratcher.{h,cpp}`) is not ported yet, so the two `dvs167` cases that play
  a record through the Scratcher (`dvs167_scratcher_plays_the_record`, `dvs167_riaa_preamp`) and
  the Scratcher-state checks of `dvs167_types_and_state` wait with it.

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

`tempo_markers` adds 7 more: the first case of `TempoMarkers190hqTests.inc`
(`edit_the_tempo_map`, line for line) plus focused cases for the header's remaining
logic: `start_tempo_clamps_and_remove_keeps_the_last_tempo`,
`glide_segments_toggle_the_ramp_before_a_marker`, `clip_fit_follows_the_last_marker`,
`nearest_marker_respects_slack_and_ties`, `tempo_text_drops_trailing_zeros` and
`move_and_remove_edges`. The two remaining C++ cases
(`resampled_audio_stays_on_the_beat`, `a_launched_scene_tempo_holds_the_markers`) need
`RackState` / `RackRenderer`, so they stay out of this crate's logic-only scope.
All 7 were verified in an isolated harness against `lynx-core` (7 passed) because the
workspace build was red at the time: `lynx-engine-host` and `lynx-fx` are compile
blockers owned by other crates. Re-run `cargo test -p lynx-engine-i` once those are green.

`smart_tempo` adds 2 more, both ported from the Smart Tempo tests in
`tests/ChordLane190pfTests.inc`: `accelerando_bars_and_plan` (bar times within 10 ms of the
truth, the plan's bar tempos within 0.5 BPM, the applied map within 10 ms, the clip unwarped
and playing to its end, smoothing drifts, a foreign tempo automation blocks it) and
`half_double_shift_and_map` (downbeat shift, half/double, hold and glide map segments and
`tick_at`). Both passed in the isolated harness (9 tests with `tempo_markers`) against
`lynx-core`, `lynx-engine` and `lynx-engine-g`. The workspace build is still red in
`lynx-pluginmodel` (`vocodex_with`), owned by another crate.

Downstream callers of the old paths (`lynx-ui-o`'s `missing_files`, `lynx-ui-p`'s ADR align)
compile and pass against the re-exports unchanged.

`dvs` adds 3 more tests, from `tests/Dvs167Tests.inc` (with `tests/DvsSignal.h`'s generated record
ported as the test helper): `types_and_state` (the combo ↔ state mapping, names, supported formats
and the format constants), `register_and_table` (20 000 register states without a repeat, a record
decoded from its own start locks onto its place) and `decoder_follows_the_record` (every format at
speeds 1 / 0.5 / 1.5 / −1: pitch within 0.005, direction, forward lock onto the place, the backward
lag, Serato CD's backwards non-lock, a scratch turn, and an unsupported type decoding nothing).
`cargo test -p lynx-engine-i` -> 23 passed (20 before this change, plus these 3); the module also
passed 3/3 in an isolated harness while other crates were red under concurrent edit.

`preview_tempo` and `tempo_dialog` add 7 more tests: the three C++ cases of
`tests/AudioX190aqTests.inc` (`preview_tempo_from_the_name`,
`preview_tempo_detected_only_for_loops`, `preview_stretch_ratio_and_beat_start`), the C++ case
of `tests/FlFix190eyTests.inc` (`tempo_dialog_buttons`), and focused cases for the dialog
actions (`dialog_press_state`, `range_re_detects_through_the_sample`,
`window_state_machine`). All 7 passed in an isolated harness against `lynx-core`,
`lynx-engine` and the real `tempo_detect` / `auto_warp` sources: the workspace build is red in
`lynx-engine-host` (`generator_catalog`, `preview_player`) and in `lynx-engine-g`
(`gross_beat`), all owned by other crates. Re-run `cargo test -p lynx-engine-i` once they are
green.

## Boundaries (unchanged from the draft)

- Sound-track decode is the `AudioProvider` the UI installs; picture decoding is behind
  `video_media`'s traits in `lynx-core-j`. Neither is duplicated here.
- Draft-only API spellings that the canonical port dropped (`Settings::loop_`,
  `make_instrument() -> VideoInstrument`, `set_audio_provider(Option<AudioProvider>)` as a
  concrete type) are not shimmed; the canonical names are `looping`,
  `make_instrument() -> Box<VideoInstrument>`, and `Option<Arc<dyn AudioProvider>>`.
