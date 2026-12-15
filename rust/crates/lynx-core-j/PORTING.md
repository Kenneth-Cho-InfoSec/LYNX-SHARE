# lynx-core-j porting notes

Owned C++ sources: `src/core/Video*`, `Movie*`, `Media*`. `src/core` has `VideoTime`, `VideoTrack`,
`VideoPlayer`, `DialogueAlign` and `Adr` (there are no `Movie*` / `Media*` files in `src/core`;
`MediaPack` is in `src/engine`, the decoders are `src/ui/VideoMedia*`).

## Ported here

| C++ | Rust | Tests |
| --- | --- | --- |
| `src/core/VideoPlayer.h/.cpp` (models, state, report, clock, instrument) | `src/video_player.rs` (`Settings`, `write`, `read`, `read_or_default`, `Info`, `parse_ffmpeg_report`, `Clock::video_time`, `AudioTrack`, `AudioProvider`, `Player`, `InstrumentHost`, `VideoInstrument`, `publish_tempo`, time-display helpers) | `VideoPlayer165Tests.inc`: `video165_fl_state`, `video165_time_display`, `video165_clock_and_report`, `video165_instrument_plays_the_track` (through a fake host); `fl_state_read_edges` (version / count gates, truncation, clamps, the long-path form, version 1 / 2 legacy states, trailing bytes) |
| `src/core/VideoTrack.h/.cpp` → `videotrack::TempoMap` (the rest is already in `lynx-core`) | `src/tempo_map.rs` (`TempoMap::new`, `ticks`, `seconds`) | `Video174dTests.inc`: `video174d_tempo_map`; `tempo_map_edges` (C++-derived edges: the default 130 bpm map, the bpm floor, non-positive times, the table's step-past-max build, extrapolation past it, interpolation inside a step, round trip) |
| `src/core/DialogueAlign.h/.cpp` | `src/dialogue_align.rs` (`features`, `align`, `warp`, `Map`, `Options`, `HOP_SECONDS`) | `Video174dTests.inc`: `video174d_dialogue_alignment`; `dialogue_align_edges` (`Map::take_at` empty / one point / clamped ends / interpolation, frame counts, `warp` degenerate inputs and constant-take normalisation, `align` on too few frames, strength 0 identity, maxRate 1 constant offset) |
| `src/ui/VideoMedia.h/.cpp` (the non-JUCE logic) | `src/video_media.rs` (`Reader`, `Frame`, `Probe`, `MediaBackend`, `ProbeCache`, `can_decode_video`, `TrackCache`, `TrackRequest`, `FrameState`, `PublishedFrame`, `FrameDecoder` + `FrameProcess` / `ProcessHost`, `SystemProcessHost` (std::process), `probe_with_command`, `run_ffmpeg_loop` / `run_native_loop`, `DecoderThread` (std::thread + cancellation), `SystemDecoder` + the cfg-gated `MediaFoundationDecoder` / `AVFoundationDecoder` markers, `native_backend_name`, `scale_bgra`, `push_s16le`, `wav_from_track`, `ffmpeg_extract_args`, `ffmpeg_install_help`, `cannot_read_message`) | direct tests (the C++ has no unit tests for these UI helpers); the process host is tested with a fake child shell command, the thread with a fake process / reader |
| the platform decoders (`src/ui/VideoMediaWindows.cpp`, `VideoMediaMac.mm`) | `src/video_media_os.rs`: Windows Media Foundation over raw COM vtables (`cfg(windows)`, documented `unsafe`), the macOS AVFoundation boundary over the ObjC runtime (`cfg(target_os = "macos")`, documented `unsafe`) | the `SystemDecoder` fake runs on Linux |
| `src/ui/VideoTracks.h/.cpp` (the non-drawing logic) | `src/video_tracks.rs` (`lane_height`, `lane_top`, `content_height`, `track_name`, `track_colour`, `Part` / `Hit`, `hit_at`, `export_clip`, `has_video`, `video_file_for`; the filmstrip plan, frame times and nearest thumbnail, the per-path strip bookkeeping (`ThumbStrip`, `ThumbStripCache::strip_for`); the WAV cache names; the import / sound-extraction plans; the mux plan and its ffmpeg arguments; the video window's decoder fit, picture area, burn-in box, title, messages and size menu, its timer (`VideoWindowTimer` / `WindowTickInput`: close on a gone track, overlay repaint past 1e-6 s, source change, frame publish, message and burn-in text), its menu and surface mouse (`VideoWindowState`: burn-in / keep-aspect / always-on-top / full-screen toggles, the size entries, double-click full screen, popup shows the menu) and the lanes drag state (`LanesDrag`: press, moved clip, `mouse_up`); the timecode label step and thumbnail tiling) | direct tests |
| `src/ui/VideoPlayerView.h/.cpp` (the non-widget logic) | `src/video_player_view.rs` (`typing_fps`, `parse_time`, `EditorModel`: end / shown time, the request rule, timer, seek, transport actions, range edits, decoder size; the options menu, the audio-clip tick helpers and the `addClip` insert; the in-place type-in boxes: `open_type_in` / `TypeInBox` captions and initial label text, `accept_type_in` for start / end / now, and the delay box (`delay_box_initial`, `accept_delay`); the editor state decisions (`PlayerViewState`: `timer_frame` publish / rail / icon, `controls_state`, `reload`, `plugin_state_changed`, `detach` / `attach`, `note_resized`, `show_still`); the file-choice gates (`video_drop_target`, `choose_file_request`, `chosen_file`, `locate_ffmpeg_request` / `ffmpeg_chooser_filter` and `PlayerViewState::ffmpeg_chosen`) and "Send audio to playlist" (`send_audio_request`, `send_audio_finished`)) | direct tests |
| `src/ui/AdrWindow.cpp`'s comp strip, time texts and take WAV | `src/adr_cycle.rs` (`comp_lane_height`, `comp_x_of`, `comp_seconds_at`, `comp_drag_range`, `take_label`, `comp_placeholder`, `CompDrag` (`mouse_down` / `mouse_drag` / `mouse_up` / `drag_rect`), `CompRange`, `timecode_text`, `parse_timecode_text`, `wav24_from_mono`; the existing `clip_index_of` now treats uid 0 as no clip like the C++) | direct tests (`comp_drag_state_laws`: the press / drag / release gates, lane clamp, time clamp, ordered range, the paint rectangle, plus a seeded random press / drag / release property) |
| `src/ui/VideoMedia.cpp`'s extraction decisions and sound-file text | `src/video_media.rs` (`track_extraction`, `sound_file_extraction`, `ffmpeg_sound_file_args`, `sound_file_message`) | direct tests |
| `src/ui/AdrWindow.cpp` record cycle, comp apply & alignment helpers (the pure logic) | `src/adr_cycle.rs` (`RecordCycle`, `Mode`, `RecordOverrides`, `CycleAction`, `TransportHost`, `perform`, `fresh_clips`, `apply_comp`, `find_guide_clip`, `clip_audio`, `resample`, `align_take_audio`, `add_take_clip`) | direct tests (a fake transport host runs a whole pass, plus comp apply, guide lookup, mono clip slicing, resampling, alignment & take clip creation) |
| `src/ui/VideoTracks.cpp`'s `cachedWav` / `soundTrackWav` / `soundFileWav` / `soundFileProblem` | `src/video_tracks.rs` (`WavCache`, `WavCacheHost`, `CacheVerdict`, `SoundFileProblem`, `cached_wav`, `sound_track_wav`, `sound_file_wav`, `sound_file_problem`) | direct tests (a fake host: cold extract + sidecar commit, checked-once reuse, mismatch / old-format / unreadable rebuild + report, the >44-byte gate, every cleanup path, once-per-file-and-reason notices) |
| `src/ui/AdrWindow.cpp` panel refresh / CSV / cells (`refresh`, `importCsv`, `exportCsv`, `timerCallback`'s shown cue, `cellDoubleClicked`, `cellClicked`, the takes double-click) | `src/adr_cycle.rs` (`current_cue_index`, `selected_take_number`, `selected_row_changed`, `insert_combo`, `phones_combo`, `ComboItems`, `refresh_plan`, `editor_text`, `AdrPanelTimer`; `import_csv_finished`, `export_csv_finished` and the chooser titles/filters over `lynx_core::adr::{from_csv, to_csv}`; `cell_double_click`, `status_menu`, `apply_status`, `cell_edit_accept`, `alt_time_editor`, `alt_time_accept`, `takes_row_count`, `take_double_click_use`) | direct tests (combo contents and ids, selection and editor gates, shown-cue repaint, import merge with id renumbering and skipped rows, export extension and status, cell columns / seek ticks / status menu / Alt-time edits, take double-click) |
| `src/ui/AdrWindow.cpp` model-edit suppression, take rename and the paint / refresh decisions (`editCue`, `editTake`, `editSettings`, `renameTake`, the takes list's `paintListBoxItem`, the cue table's `paintRowBackground` / `paintCell`, `CompStrip::paint`'s lanes and playhead, `refresh`'s getters) | `src/adr_cycle.rs` (`edit_cue`, `edit_take`, `edit_settings`, `TakeRename`, `take_rename`, `rename_take`, `TakeRowBackground`, `TakeRowPaint`, `take_row_paint`, `CueRowBackground`, `CueRowPaint`, `cue_row_paint`, `CueCellPaint`, `cue_cell_paint`, `CompLane`, `comp_lanes`, `comp_playhead`, `SettingsForward`, `seconds_combo_id`, `settings_forward`) | direct tests (`adr_edit_suppression_and_rename_take`, `adr_paint_decisions`, `adr_cue_table_paint_and_edit_settings`: unchanged edits suppressed, take-wide edit, rename gate / trim / channel rename, row stripes and play dots, cue-row stripes / playhead bar, cue-cell columns / omit colour, comp lanes and spans, playhead edges, combo ids and toggles) |
| `src/ui/VideoMedia.cpp`'s `decodeTrack` / `decodeTrackWithFfmpeg` (the parts that are data in / data out) | `src/video_media.rs` (`TRACK_RATE`, `TrackDecodeSource`, `track_decode_source`, `decode_track_reserve`, `ffmpeg_decode_track_args`, `track_from_s16le_chunks`) | direct tests (`decode_track_decision_args_and_assembly`: the source decision, the reserve, the arguments, chunk stitching, the dropped half frame / half sample, empty decode) |
| `src/ui/VideoPlayerView.cpp`'s `keyPressed` (left / right frame step) | `src/video_player_view.rs` (`ArrowKey`, `EditorModel::frame_step`, `EditorModel::key_seek`) | direct tests (`arrow_keys_step_one_frame`: the 25 fps and fallback-30 steps, the ends, the ignored key, the slaved ticks path) |
| `src/ui/VideoTracks.cpp`'s `muxWithVideo` attempt loop and `showMenu`'s clip / timecode actions | `src/video_tracks.rs` (`MuxOutcome`, `mux_log_tail`, `run_mux_attempts`; `split_clip_at_playhead`, `move_clip_start_to_playhead`, `clip_start_timecode_text`, `accept_clip_start_timecode`, `delete_video_clip`, `add_video_track`, `set_frame_rate`, `start_timecode_text`, `accept_start_timecode`, `toggle_timecode_ruler`, `toggle_burn_in`) | direct tests (`mux_attempts_run_in_order_until_one_wins`, `lane_menu_clip_and_timecode_actions`: attempt order and win conditions, the 600-character log tail, snapped split / move, the timecode boxes, delete, frame rate and toggles) |

Codec calls are behind traits: `AudioProvider::provide(path, wait)` is the ffmpeg decode hook (the UI
installs it with `set_audio_provider`), `MediaBackend` / `Reader` are the system / ffmpeg decoders,
and `InstrumentHost` / `Player` are the engine's calls into the video instrument. Nothing here
decodes or touches an OS API itself.

## Skipped: already ported in another crate

- `src/core/VideoTime.h/.cpp` → `lynx-core/src/videotime.rs`.
- `src/core/VideoTrack.h/.cpp` (clips, tracks, settings, edits, `ticks_for_seconds`, path check) →
  `lynx-core/src/song/video.rs`. Only the `TempoMap` class was missing, so it lives here.
- `src/core/Adr.h/.cpp` → `lynx-core/src/adr.rs`.
- `src/engine/MediaPack.{h,cpp}` → `lynx-engine-host/src/media_pack.rs`.

## ADR record / align cycle: the split

`lynx-ui-p/src/adr_panel.rs` already owns the ADR panel's model actions (cue add / edge / delete /
import merge, take use / delete / collect, comp strip mapping). It documents that the widgets, the
record cycle (engine transport) and the alignment thread stay in the host. The record cycle lives
in `src/ui/AdrWindow.cpp` and drives `AudioEngine` (record options, arming, transport, pass-by-pass
take collection); it needs the engine, which this core crate does not depend on, so the engine
calls stay with the host. `adr_cycle.rs` keeps what can be expressed without it: the cycle state
(`Idle` / `Rehearse` / `Record` / `Playback`), the planned [`CycleAction`]s (capture / apply / restore
the record options, arm the insert, set the loop and song mode, seek, start playback, monitoring,
collect the takes), the `RecordOverrides` for `AudioEngine::RecordOptions`, the start / stop / finish
transitions and `fresh_clips` (which playlist entries a pass added). The host performs the actions;
the cue → take assignment is `adr_panel`'s `collect_takes`, and the cue / signal / comp maths is in
`lynx-core`'s `adr` (`comp_spans`, `signals_at`, `beep_times`, `render_beep`).

## API notes

- `Settings::loop` is `Settings::looping` (`loop` is a Rust keyword).
- `VideoInstrument::configure` takes `&mut self` (it replaces the decoded track); the audio-thread
  methods take `&self` like the C++ instrument.
- The C++ tempo slot's atomic pointer plus retired-map deque is an `Arc<TempoMap>` behind a `Mutex`;
  old maps stay alive while a reader holds them, without a fixed retirement count.
- `utf8`/`utf16` keep the C++ byte-level path encoding (surrogate pairs included).
- `MediaBackend::file_exists` is the one OS check the probe cache needs; everything else in
  `video_media` is data in / data out.
- `TrackCache` is the state machine of `provideTrack`: the caller schedules the background decode on
  `Scheduled` and calls `finish` when it ends (`wait` = `DecodeNow`).
- `FrameDecoder` is `FrameDecoder`'s thread loop without the thread: `step_native` / `step_ffmpeg`
  perform one iteration and return the C++ wait in milliseconds, so the host owns the sleeping.
  `run_native_loop` / `run_ffmpeg_loop` are that host loop (a `keep_going` predicate and a sleep
  closure). The ffmpeg process is a `FrameProcess` started through `ProcessHost`;
  `SystemProcessHost` is the real one over `std::process` (piped stdout, `kill` + `wait`, dropped
  children killed), and `probe_with_command` reads ffmpeg's stderr report. This covers the queue,
  the backpressure (a wait while the next frame is far ahead), the seek / restart on a jump or
  drift, the end / error path, the late-frame drops and the frame timestamps.
- `SystemDecoder` is the OS decoder boundary (`backend_name`, `decode_audio`); on Windows /
  macOS the `MediaFoundationDecoder` / `AVFoundationDecoder` marker traits are compiled in, and
  `native_backend_name` gives the platform's name (empty on Linux). The fake in the tests
  implements `SystemDecoder`.
- `InstrumentHost` is the `core/Instruments.h` subset the video player takes part in: note events
  (plain, MIDI channel, port), all-notes-off / cut, the declick / pan-law / wrapper flags, MIDI
  messages, the pitch wheel state (`wheel_cents`), live pitch, controllers, key-shift preparation,
  voice length / shifter count, channel levels, parameters (`set_parameter`, timed ones,
  `parameter_value`), latency, slides / porta, play position, the next-note expression / gain /
  modulation / release / fine pitch, transport started / reset, settle, controller outputs,
  selected program, song tempo / tempo ratio, stopped sleep, MIDI / hardware / own-note outputs,
  the note source and `begin_chunk`, plus `prepare` / `configure` / transport / `render` /
  `transport_stopped` / `panic`. `lynx-instruments` exists but has no framework yet; the
  sampler-only hooks (`useShifterStock`, `setVoiceShaper`, `setHardwareIo`) need types from
  unported crates and have no meaning for the video player.
- `adr_cycle`'s `TransportHost` is the engine side of the record cycle and `perform` maps every
  `CycleAction` onto it, so a fake host can run a whole pass.
- `DecoderThread` is the OS thread: `spawn_ffmpeg` / `spawn_native` start the ported loop, the
  `Arc<AtomicBool>` stop flag cancels it between steps (`join` waits, `Drop` stops and joins). The
  loop's sleeps are the `sleep` closure the caller passes, so nothing sleeps by itself. A process
  blocked inside `read` ends when the child returns data or is killed.
- `video_media_os.rs` holds the platform decoders: on Windows a Media Foundation source reader
  (RGB32 video frames, 16-bit PCM stereo sound) through raw COM vtable structs; on macOS the
  AVFoundation boundary (`AvReader`) over the ObjC runtime (asset metadata, BGRA frames from the
  video output, 16-bit stereo PCM from the audio-mix output, a new reader per seek), with
  `CMTime`/`CGSize` struct returns handled per architecture. Both are `cfg`-gated and documented
  `unsafe`; the Linux build compiles neither and tests the `SystemDecoder` fake.
- `video_tracks.rs` is the lanes' geometry and hit parts as data (the JUCE view, thumbnails and
  windows stay with the host).

## Status

`cargo test -p lynx-core-j`: 115 passed, 0 failed. No `todo!()` or stubs.

Not ported here: the JUCE widgets and windows (`VideoPlayerView`, `VideoTracks`) and the Video174d
tests that belong to other crates (`VideoTime`, `Adr`, song length). The `Instrument` interface of
`core/Instruments.h` is represented by the `InstrumentHost` subset until that interface is ported;
the sampler-only `useShifterStock` / `setHardwareIo` hooks need `ShifterStock`, `LiveInput` and
`HardwareOutput` from crates that are not ported yet (`setVoiceShaper` is in, with a `VoiceShaper`
trait).
