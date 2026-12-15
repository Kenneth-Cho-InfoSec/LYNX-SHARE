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
  consumes it is ported (`scratcher`), with its `dvs167` cases (`dvs167_scratcher_plays_the_record`,
  `dvs167_riaa_preamp`, the Scratcher-state checks of `dvs167_types_and_state`) in that module's tests.

- `scratcher` (`src/core/Scratcher.{h,cpp}`, rounds 165g / 167c): the engine and its pure logic, no
  stubs. `param`, `Range` / `control_range`, `value_of_raw` / `raw_of_value` / `quantize`,
  `transport_of` / `transport_value`, `rotations_of`, `timecode_of` / `timecode_value`, `param_text`,
  `defaults`, `State` / `parse` / `to_fl`, `Turntable` / `prepare_sample`, the RIAA coefficients,
  `Engine` (the motor and Hold platters, FL's 2nd-order smoother, the DC blocker, the smoothed gain
  and pan, the end-of-block copy and sample swap, and the DVS playback of the record) and
  `loads_dropped_file`, and the slot wrapper (`ScratcherEffect` / `make`: a parameter reaches
  the engine only when it changed since the last block, or on the first block after a reset, the
  Timecode type / RIAA settings are applied every block, and `control_output(0)` reports the
  platter's position for the editor, the other outputs 0 — the wrapper's logic without the
  host's `Effect` base).

## Remaining `src/engine` files in this batch

`src/engine` has exactly one `Video*`/`Media*`/`Decoder*` file: `MediaPack.{h,cpp}`. It is
already ported in `lynx-engine-host/src/media_pack.rs`, so it is re-exported here
(`lynx_engine_i::media_pack`, dependency on `lynx-engine-host`) rather than copied again.

## Tests

`cargo test -p lynx-engine-i` -> 36 passing (the canonical video suites live in `lynx-core-j`,
43 tests, covering the same `VideoPlayer165Tests.inc` / `Video174dTests.inc` cases):

- `video_player_state_round_trips_through_the_reexport` (state round-trip, `td` aliases,
  `TempoMap` ticks/seconds inverse)
- `dialogue_align_reexport_aligns_identical_signals`
- `media_pack_reexport_reads_a_wav_layout`

`tempo_markers` adds 9 more: the first case of `TempoMarkers190hqTests.inc`
(`edit_the_tempo_map`, line for line) plus focused cases for the header's remaining
logic: `start_tempo_clamps_and_remove_keeps_the_last_tempo`,
`glide_segments_toggle_the_ramp_before_a_marker`, `clip_fit_follows_the_last_marker`,
`nearest_marker_respects_slack_and_ties`, `tempo_text_drops_trailing_zeros`,
`move_and_remove_edges`, and the pure setups of the two renderer cases
(`markers_hold_their_tempo_between_points` from `resampled_audio_stays_on_the_beat`,
`a_marker_at_zero_sets_the_start_tempo` from `a_launched_scene_tempo_holds_the_markers`).
Those two cases still need `RackState` / `RackRenderer` for their rendered checks, so they
stay out of this crate's logic-only scope.
All 7 were verified in an isolated harness against `lynx-core` (7 passed) because the
workspace build was red at the time: `lynx-engine-host` and `lynx-fx` are compile
blockers owned by other crates. Re-run `cargo test -p lynx-engine-i` once those are green.

`smart_tempo` adds 4 more: the two Smart Tempo tests in
`tests/ChordLane190pfTests.inc` and two edge tests from the header's own logic:
`accelerando_bars_and_plan` (bar times within 10 ms of the
truth, the plan's bar tempos within 0.5 BPM, the applied map within 10 ms, the clip unwarped
and playing to its end, smoothing drifts, a foreign tempo automation blocks it),
`half_double_shift_and_map` (downbeat shift, half/double, hold and glide map segments and
`tick_at`), `map_smoothing_offset_and_analysis_edges` (the map's hold / equal-tempo glide /
past-the-last segments and its inverse, the smoothing's triangular weights at the borders,
the offset's scheduler rule and the analysis' refusals) and
`plan_and_apply_refuse_what_they_cannot_write` (bad clip indices, fewer than two downbeats,
an offset past every downbeat, a missing channel, a non-audio clip, and apply's unwarp and
refusals). Both passed in the isolated harness (9 tests with `tempo_markers`) against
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
`cargo test -p lynx-engine-i` -> 36 passed (23 before the Scratcher port, plus its 9 tests, 2 tempo-marker edge tests and 2 Smart Tempo edge tests).

`scratcher` adds 12 tests, from `tests/FlScratch165Tests.inc` and `tests/Dvs167Tests.inc`:
`controls_and_state` (ranges, steps and text, the state's parse and round-trip, the refused
versions), `sample_as_fl_hosts_it` (the 16-bit rounding, the extra frame, the 48 kHz resample),
`motor_mode` (441 Hz at Speed 0.5, 882 at 1, 220.5 at 0.25, backwards, stopped silence, the input
passing, the sample taking over at the end of the first block), `hold_mute_pan`,
`editor_takes_sample_drops` (`loads_dropped_file`), `timecode_type_and_state`,
`scratcher_plays_the_record` (2 s of record from 10.25 s: the output names the record's place
within 0.003, the needle lift holds then fades), `riaa_preamp` (the coefficients and the
+19.3 dB at 20 Hz / −12 dB at 10 kHz response) and `empty_block_still_ends_the_block` (the
end-of-block copy and sample swap also run for an empty block, as in C++), plus the slot wrapper:
`slot_wrapper_motor_mode` (the slot cases of `flscr165_motor_mode` through `ScratcherEffect`:
the first block adds nothing, 441 Hz at Speed 0.5 once settled, `control_output(0)` runs
backwards under a backwards transport and the other outputs are 0),
`slot_wrapper_without_a_sample_passes_the_input` (the C++ `make(nullptr)` case) and
`slot_wrapper_reset_resends_and_changes_apply` (a reset re-sends the unchanged parameters, and a
changed Timecode type reaches the engine). The remaining C++ slot case
(`flscr165_render_test_import`, an `.flp` import) stays out of this crate's logic-only scope.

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
