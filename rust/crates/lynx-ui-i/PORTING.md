# lynx-ui-i porting notes

The C++ sources this crate owns are the Playlist files other than `PlaylistComponent.cpp`:
`src/ui/PlaylistComponent.h` (the component's state and non-drawing decisions),
`src/ui/PlaylistPoints190lw.inc`, `src/ui/PlaylistRange190pa.inc` and
`src/ui/PlaylistStretch190st.inc`. The JUCE component and the final `juce::Graphics` calls stay with the host.

`cargo test -p lynx-ui-i` is green (145 tests).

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
  neighbours), the audio-slide seconds, the knife line, the move / resize / trim / slip deltas, and the
  fade hints (`tension_text`, `fade_length_text`).

### Range / point host-glue decisions (`PlaylistRange190pa.inc`, `PlaylistPoints190lw.inc`) - `src/range_state.rs`, `src/point_state.rs`
- `range_state`: the pure mouse-down action (ignore / Ctrl+Alt draw / hit-range menu or move / Clip-launch plain
  drag start / clear-and-pass-through) and the mouse-up action (replay a plain click, commit range, commit move).
  Geometry/command maths stay in `lynx-platform`'s `playlist_range`.
- `point_state`: the pure mouse-down action (start pen / start point move / start point band with add/whole-height
  rules / clear-and-pass-through), the band mouse-up decision (select point / select clip / keep band), the pen
  start distance and the C++-exact pen thinning tolerance (1.5 px of the body, clamped 0.4%..2%). Point maths
  stay in `lynx-platform`'s `playlist_points`.
- `RangeEdit` (`range_state`): the draw/move drag itself — `begin` from the mouse-down decision, `drag_update`'s
  draft, `up` (replay a plain click / commit the drawn range / apply `rangeedit::move_range`), and the range keys
  and menu commands over the core `rangeedit` (copy/cut with the clipboard's newest flag and top track, clear,
  paste through `paste_target` with its skipped-lane count, duplicate, split, render's clip list, deselect),
  keyed with `lynx-platform`'s `range_key_command`. Tests from `tests/AutoModes190paTests.inc`.
- `PointEdit` (`point_state`): the pen / band / group-move drags and the point keys — the pen starts 3 px from
  the press, draws with `drawmode::draw_line` and thins on release over the stroke's tick span (a click toggles
  the clip instead), the band selects through `playlist_points::band_selection` and releases to a point / clip /
  kept band, the move re-applies `moved_points` from the press snapshot (Shift/Ctrl pressed after the click
  constrain it), and Delete/Esc/Cmd+C/X/V edit through `autopoints` (the point clipboard, an incoming
  cross-window clipboard on paste). The spot, tick/value mapping and repaint stay host. Tests from
  `tests/Issues190lwTests.inc`.
- `ClipGainDrag` (`src/drag.rs`): the gain handle's group drag — the candidates are the selection when the
  pressed clip is in it (else just that clip), audio clips only, each from its press gain by one dB delta, plus
  `clip_gain_text` (-INF at the floor) and the drag hint.
- Take-lane swipe (`Drag::swipe`, round 177c; `src/drag.rs`): `SwipeStyle` / `SWIPE_STYLE` (`Both`) with
  `drag_swipes` / `selection_swipes`, `CompGroup` / `comp_group_of` / `is_comp` / `is_comp_lane` /
  `has_time_selection` (the no-group value is the C++ `{-1,-1,-1}`), `SwipePress` / `swipe_press_starts`
  (hit, neither edge, no Ctrl, tool swipes, audio on a comp lane, below the title), `swipe_tick` (half-grid
  step when snapping), the `SwipeEdit` drag (move clamped at 0, Alt unsnapped, normalized painted range,
  release hands `(lane, from, to)` to the host's `comp::swipe` and clears the lane), its hint, and
  `swipe_selection_target` for "Send the time selection to the comp". Tests from `tests/Comp177Tests.inc`
  (`comp177_three_ways_to_swipe`, `comp177_groups_and_loop_takes`) against the `PlaylistComponent.cpp`
  press/move/up/paint code; the comp edit itself (`comp::swipe` / `swipeSelection`) stays with the host.

### Magic lasso (`src/core/MagicLasso.h`) - `src/magic_lasso.rs`
- The mouse trail (loop closing, pauses, capture, the 250-point tail), the polygon tests, the clip's inset test
  rectangle and what a closed loop does (select or zoom to the selection). Tests from
  `tests/Playlist189gTests.inc`.

### Track header gestures (`src/core/TrackHeaderGestures.h`) - `src/track_header.rs`
- The press's selection mode and clip pick, the range across the headers, the resize band and its
  heights, grouping past the top, the two side strips, the band's targets (`band_targets`
  copies a change to the other selected tracks, the current track when none is selected) and the
  header clip box (`clips_on_tracks`: the tracks between the press and the mouse, folded tracks and
  pattern blocks skipped).
  Tests from `tests/Issues190ftTests.inc`.

### Linked track header layout (`src/core/TrackHeaderLayout.h`) - `src/track_header_layout.rs`
- `Element` (Mute, Solo, record arm / input, Volume, Pan, I/O), its id and name, `Layout` (shown flags, the volume
  knob, the default, "hide=…;volume=knob" text and its parser, the current setting), `Body` / `body` (the fader, capped
  at 150 px, the pan knob 6 px after it, the I/O column 10 px after that when at least 96 px fit) and `io_rows` (input,
  output, sends and the "+N more" row). Test from `tests/Custom190ssTests.inc`.

### Playlist component decisions (`src/ui/PlaylistComponent.cpp`) - `src/playlist_component.rs`
- `menu_tracks`: the track menu's track and the other selected tracks when it is one of them.
- `ClipHitGeometry`, `ClipHit`, `clip_at`: the clip under the mouse (the last drawn one on the row's track) and its
  left / right edge, the left edge only from 24 px of clip width and with "Allow resizing from left".
- `clips_of_patterns`: the pattern clips of the chosen patterns, in Playlist order (Select by pattern).
- `picker_drag_description` / `parse_picker_drag`: the Picker drag's text (`lynx-picker|kind|entries`) and its
  reading (prefix, three parts, a known kind, one non-empty entry, JUCE's leading-integer parse).
- `track_clip_use_count`: how many clips play a track clip, once per song, and only when the song has track clips.
- `pattern_inserts` / `activity_step`: each pattern's mixer inserts (sorted, unique) and the activity strip's
  brightness step (-9 / -18 / -30 dB, no audio full). The meter's decay stays host.
- `describe_link_plan`: the link-tracks confirmation's text (each change kind, repeating tracks, 24 lines then
  "...and N more", the undo note).
- `ClipKey`, `clip_key`, `clip_keys_in_order`, `clip_keys`: the selection's content keys for `selkeep::remap`.
- `CacheView`, `cache_view`, `CacheShift`, `CacheGeometry`, `cache_shift`: the cached picture's key (the pinned band's
  scroll and rows folded into y) and when it can be shifted (same zoom, track heights, track count, overlays and size;
  whole physical pixels; one direction; no pinned band with a vertical scroll), with the moving area and the pattern
  blocks under it. The sticky titles and held bands stay host drawing (they need the clip's title font and its paint).
- `ScrollLimits`, `scroll_limits`: the horizontal range (song length plus 16 bars, at least the view), the vertical
  content (tracks minus the pinned band plus the scrolled mixer rows), the clamped scroll, the overview's minimum
  length and the view heights. `glide_target_x` / `glide_target_y`: the glide's clamped, whole-pixel target.
- FL vertical zoom levels (round 190td) and Shift+5 track fitting (round 190tc): `fl_zoom_levels` (Pattern look
  only), `fl_zoom_level` (round((row-16)/2) clamped 0..132; 26 px = 5, 48 px = 16), `stepped_fl_zoom_level`,
  `track_zoom_for_fl_level`, `max_track_zoom` (4x or the 280 px top row over the base), `clamp_track_zoom`,
  `zoom_recent` (400 ms), `track_wheel_zoom` (Alt+wheel steps 3 levels a notch in the Pattern look, else
  `gesture::wheel_zoom_factor`), `track_zoom_hint` ("Zoom level N" / "Track height (vertical zoom)"),
  `tracks_of_selected_clips`, `fit_fl_zoom_level` / `fit_zoom_level_to_span` (the 4-try fit loop, level 132 for one
  clip) and `centered_span_scroll`. The row<->level law itself stays in `lynx-platform::playlist_view`. Tests from
  `tests/Pat6_190ooTests.inc`, `src/Details190tdCheck.inc` item 74 and `src/FlParity190tcCheck.inc` item 3.
- `setTrackZoom` anchoring and the zoom settle (rounds 174f / 190td): `track_zoom_change` (clamped zoom, `None`
  within 1e-4 of the current), `clamped_anchor_y`, `anchor_within`, `anchored_scroll_y` and the two-phase
  `begin_track_zoom` / `TrackZoomAnchor::scroll_y_after` (the track under the mouse stays put across the layout
  refresh), plus `ZoomSettle` (120 ms stillness, the 400 ms recency stamp). The host applies the zoom, refreshes
  its layout and asks for the scroll; painting stays host.


### Simple automation rows and the region loop (`PlaylistComponent.cpp`, rounds 190jr / 190cg) - `src/simple_auto.rs`
- `lane_shown` / `lane_value_of`: a tempo lane with a view range shows that range, every other lane (and a tempo
  lane without one) shows 0..1.
- `simple_auto_target` (the remembered header target while its insert / effect slot still exists, else the insert's
  volume), `simple_auto_lane`, `simple_auto_current` (volume / pan / effect parameter, 0.5 otherwise),
  `simple_auto_on` (the automation view, a Simple header, a real track with an insert, not folded away).
- `region_loop_continues`: the next clip on the track starts at this one's end and plays the same thing.

### Stretch grip (`PlaylistStretch190st.inc`, #291) - `src/warp_markers.rs`
- `grip_active` (the STRETCH switch and layout, a forward audio clip of a real channel), `grip_band` (under the title),
  `grip_press` (inside the band, not on a flag, grab >= 1 tick), `grip_drag_length` (the drag target, the grid snap
  unless Shift / Alt, the stretch law), `grip_text_values` and `grip_wheel` (Ctrl / Shift are the host's, Alt is fine).

### Split at silence (`src/core/StripSilence.h`, the Playlist's audio clip menu) - `src/strip_silence.rs`
- `Options`, `Span`, `kept_spans`: the parts of a clip's frames to keep (5 ms peak windows, the threshold, the minimum
  silence that stays inside, pre-roll / post-roll, joining spans).
- `split_clip`: the clip becomes its pieces (start and offset move together, the first / last piece keeps the fade in /
  out, automatic crossfades are cleared). Tests from `tests/Community190hpTests.inc`.

### Time navigation (`PlaylistComponent.cpp`) - `src/time_nav.rs`
- `marker_add_tick` / `loop_place_tick` (and `bar_near`): the bar line nearest the view's left edge, the song position
  when it is in view (Add one... / Add key marker), and the time selection's start first (FL FUN_01229d20 / FUN_0122bb80).
- `time_around_selection`: the time selection spans the selected clips, or the view, and toggles off.
- `move_time_selection`: the selection moves by its own length, not before the song's start (FL FUN_00e43ea0).
- `split_at_playhead`: the clips crossing the tick (the selected ones, else all), cut there; the pieces are returned.
- `marker_label` / `marker_tag_at`: the ruler tag's text (the signature fraction, the action's symbol or name, the key
  marker's note, `*`) and the tag hit test (the band, the later tag on top, the text's width). C++-derived tests; the
  transport / view application and drawing stay host.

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
- The rest of `PlaylistComponent.h` / `.cpp`: the other drag kinds (seek/listen, pan and the zooms, lane draw /
  point / tension, perf-launch, markers), the track header menu flows and the painting stay with the host
  (paint, erase, mute sweep, knife application, time selection / range move and clip gain are in `src/drag.rs` /
  `range_state`). Some of it is in `lynx-ui-b`'s `PlaylistState` and `lynx-platform`'s `playlist_view` /
  `playlist_range`.
- `PlaylistPoints190lw.inc` / `PlaylistRange190pa.inc`: spot finding (`curveSpotAt`, `nearLaneLine` is in
  `lynx-platform`), the cross-window clipboard publish/claim, the range menu's JUCE menu, and the repaint/hint
  wiring stay host glue; the point/range drag and key state machines are `PointEdit` / `RangeEdit` above, and
  the geometry/command maths are in `lynx-platform`'s `playlist_points` / `playlist_range` (not duplicated).
- Key-map registration (`KeyMap`, actions and chords) is in the key-map port, not in this crate.
