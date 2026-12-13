# lynx-ui-i porting notes

The C++ sources this crate owns are the Playlist files other than `PlaylistComponent.cpp`:
`src/ui/PlaylistComponent.h` (the component's state and non-drawing decisions),
`src/ui/PlaylistPoints190lw.inc`, `src/ui/PlaylistRange190pa.inc` and
`src/ui/PlaylistStretch190st.inc`. The JUCE component and the final `juce::Graphics` calls stay with the host.

`cargo test -p lynx-ui-i` is green (46 tests).

## Checked first, not duplicated

- `lynx-platform`'s `playlist_points` already ports `PlaylistPoints190lw.inc` (the pen modifier, clip-time
  mapping, the rubber band's selection, the move delta, the thinning tolerance) with tests from the same round.
- `lynx-platform`'s `playlist_range` already ports the range / razor edit of `PlaylistRange190pa.inc` (range
  from corners, rectangles, hit test, drag, keys, menu) against `lynx-core`'s `TrackRange` and `rangeedit`.
- `lynx-ui-b`'s `playlist::PlaylistState` already ports the view / zoom / clip selection / time selection of
  `PlaylistComponent.cpp`.
- `lynx-core`'s `clipops` already has `shift_clips_in_time`, `pixel_step_ticks` and `inverted_selection`;
  `noteedit` has the group helpers; `playlistops::autolanes` has the lane owner; `rackops` has
  `remove_channels`. They are reused, not copied.

## Ported

### View options (`src/core/PlaylistViewOptions.h` + `src/core/PinnedTracks.h`) - `src/view.rs`
- `headerwidth`: the draggable track-header column (clamped extra width, grip hit test, drag clamp to half the
  Playlist). Tests from `tests/Playlist190jqTests.inc`.
- `pointerclick`: the "pointer click" extra (switch state, single click = pointer / double click = place on an
  empty spot with the Pencil or Brush).
- `cliplanes`: the projection of automation clips as lanes under their owner track (`owner_of_track`,
  `project`, `Projection` accessors, `moved_track`, `lane_clip_lists`, `clip_start_value`, `clip_end_value`,
  `tracks_to_fold`), the per-layout switch and the "fold lanes on open" flag.
- `patternclipopen`: `enabled`, `set_enabled`, `opens_piano_roll` (PR #344 double-click target for pattern clips and
  Picker patterns). Tests from `tests/PlaylistView190soTests.inc`.
- `pinned`: pinned tracks (`is_pinned`, `pinned_count`, `pin_targets`, `pin_first`, the 40 % band height) on top
  of the projection. Tests from `tests/PlaylistView190soTests.inc`.

### Mixer rows, wide meters, marker jump (`src/core/MixerRows.h`, `src/core/MarkerJump.h`) - `src/rows.rs`
- `mixerrows`: returns (Live's return flag and parallel send targets, not group buses, side-chains or the
  Current track) and the section's row order (returns, then Master). Row height clamp.
- `widemeter`: the dB position, gain to dB, the peak text and the peak hold.
- `markerjump`: marker number to index and the number key (plain 1-9, no modifier, typing keyboard off).
  Tests from `tests/PlaylistView190soTests.inc`.

### Clip edits (`src/core/ClipOps.h`) - `src/clip_edit.rs`
- `shift_clips_track` (Shift+Up/Down, held to tracks 0…499), `shift_clip_content` (Shift+wheel nudge, held at
  offset 0), `scroll_to_show_edge` (the scroll that follows the leading edge), `clips_of_source` (Select by
  selected source, an audio clip of another channel of the same file counts). Tests from
  `tests/PlaylistKeys190agTests.inc`, `tests/Playlist189eTests.inc` and `tests/Playlist189gTests.inc`.

### Playlist track tools (`src/core/PlaylistTrackOps.{h,cpp}`) - `src/track_ops.rs`
- Lock to content (`dominant_clip`, `auto_name`, `toggle_lock_to_content`, `apply_lock_to_content`, `lock_all`),
  size lock (`is_size_locked`, `toggle_size_lock`, `unlock_size`), `send_pattern_instances_here`,
  `reset_empty_tracks`, `set_all_groups_collapsed`, `unused_audio_clip_channels`,
  `purge_unused_audio_clips`, `unique_track_name`, `tracks_to_clone`, `clips_of_channel`, `is_variant`,
  `stretch_audio_clip` (with / without "Create variants"). Tests from `tests/Playlist168fTests.inc`.
- `auto_name_clips` (FL's Auto name clips), `merge_pattern_clips` and `merge_similar_pattern_clips` (Ctrl+G /
  Ctrl+Shift+G), `check_automation_merge`, `automation_links_conflict`, `automation_merge_samples`,
  `merge_automation_clips` and `merge_automation_clips_lossy` (Ctrl+Alt+G), `insert_track` and `clone_tracks`
  with `CloneOptions`. The pattern merge and the clone are tested from `tests/Playlist168fTests.inc`; the
  automation merge has a state test of its own.

### Stretch / warp markers (`PlaylistStretch190st.inc`) - `src/warp_markers.rs`, `src/drag.rs`
- `filemarkers` - `src/filemarkers.rs`: `FileMarker`, `regions`, `Flag` / `flags` (a cue point where the clip
  plays it), the hint text, `copy_to_song`, the WAV-path guard, the file-frame -> clip-tick mapping (warped
  through the clip's warp markers, else linear by frames-per-tick) and the flag hit test. The Rust sample model
  (`lynx-engine`'s `SampleData`) has no file markers, so the marker type is defined here.
- `warp_markers`: marker hit testing on the flag strip and on the body, the double-click's file second, grid
  snapping, the stretch speeds, the marker menu, the stretch-grip maths (band height, drag target, length,
  wheel / key steps) and the marker commands (`begin_edit`, `auto_warp`, `quantize_attacks`, `quantize`,
  `add_marker`, `add_marker_at`, `move_marker`, `remove_marker`, `clear_markers` / `remove_all`,
  `editable_markers`, `ensure_markers`, `sync_length`) behind a `SampleAnalysis` trait. `warp_edit` /
  `warp_tools` / `stretch_grip` are ported in `lynx-engine-g`, but that crate does not build in this workspace
  right now, so the warp laws (`beat_at`, `seconds_at`, `clip_tick_of_beat`, the minimum gaps, the grip
  lengths) are kept here with the same maths and should move back to it once it builds.
- `drag`: the `Drag` kinds, the fade handle / fade tension, the warp marker drag (snapped, clamped by its
  neighbours), the audio-slide seconds, the knife line, and the move / resize / trim / slip deltas.

### Range / point host-glue decisions (`PlaylistRange190pa.inc`, `PlaylistPoints190lw.inc`) - `src/range_state.rs`, `src/point_state.rs`
- `range_state`: the pure mouse-down action (ignore / Ctrl+Alt draw / hit-range menu or move / Clip-launch plain
  drag start / clear-and-pass-through) and the mouse-up action (replay a plain click, commit range, commit move).
  Geometry/command maths stay in `lynx-platform`'s `playlist_range`.
- `point_state`: the pure mouse-down action (start pen / start point move / start point band with add/whole-height
  rules / clear-and-pass-through), the band mouse-up decision (select point / select clip / keep band), the pen
  start distance and the C++-exact pen thinning tolerance (1.5 px of the body, clamped 0.4%..2%). Point maths
  stay in `lynx-platform`'s `playlist_points`.

### Magic lasso (`src/core/MagicLasso.h`) - `src/magic_lasso.rs`
- The mouse trail (loop closing, pauses, capture, the 250-point tail), the polygon tests, the clip's inset test
  rectangle and what a closed loop does (select or zoom to the selection). Tests from
  `tests/Playlist189gTests.inc`.

### Gestures (`src/core/EditorGestures.h`) - `src/gesture.rs`
- `zone_at` (edge hit testing with `EdgeRules`), `Target` / `target_for`, the left-press `Action` with
  `left_action` (Ctrl box / toggle, Shift copy, the Playlist's fade / gain / automation / clip-menu handles, the
  Select-tool resize extra), `Cursor` / `cursor_for`, the anchored zoom and wheel zoom factor, and Esc's
  clear-then-close decision. Test from `tests/Playlist189gTests.inc`.

## Remaining

- `PlaylistStretch190st.inc` / the host glue: the drawing of the file flags, the speed labels and the grip band,
  the popup menus, and the host sample-analysis wiring behind auto-warp / quantize (the commands themselves are
  ported behind `SampleAnalysis`). Once `lynx-engine-g` builds, move the duplicated warp laws (`beat_at`,
  `seconds_at`, `clip_tick_of_beat`, gaps, grip lengths) back to it.
- The rest of `PlaylistComponent.h` / `.cpp`: the remaining drag kinds (paint, erase, mute sweep, knife
  application, time selection / range move, clip gain), the track header menu flows and the painting stay
  with the host. Some of it is in `lynx-ui-b`'s `PlaylistState` and `lynx-platform`'s `playlist_view` /
  `playlist_range`.
- `PlaylistPoints190lw.inc` / `PlaylistRange190pa.inc`: the remaining point/range mouse/keyboard state machines
  (the actual edit application, selection mutation, repaint/hint wiring) stay host glue; their pure down/up
  decisions are in `range_state` / `point_state`, and the geometry/command maths are in `lynx-platform`'s
  `playlist_points` / `playlist_range` (not duplicated).
- Key-map registration (`KeyMap`, actions and chords) is in the key-map port, not in this crate.
