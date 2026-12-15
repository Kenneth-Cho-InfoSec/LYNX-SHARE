# lynx-ui-p

The non-drawing logic of the `src/ui` files this crate owns: `Adr*`, `VideoTracks`,
`VideoPlayerView` and `VideoMedia`.

## Ported

| C++ | Rust | What |
| --- | --- | --- |
| `ui/AdrWindow.cpp` (panel actions) | `adr_panel.rs` | add cue, set in/out, delete cue, CSV import merge, use / delete / add / collect takes, comp strip time ↔ x |
| `ui/AdrWindow.cpp` (take rows) | `adr_takes.rs` | the selected row's take, edit one take, Circle (toggle), Rate (0-5 then none), Rename (trimmed name on the take and its clip's channel) |
| `ui/AdrWindow.cpp` (cue cells, combos) | `adr_table.rs` | double-click column actions, status menu, id / character / line edits, time-click seek ticks, typed timecode in / out (ordered, in never below 0), mixer insert and headphone output items with the selected id |
| `ui/AdrWindow.cpp` (comp strip mouse) | `adr_comp_strip.rs` | drag on a take's lane (lane from y, range from x, clamped), the chosen range on mouse-up (ordered, over 0.01 s, handler), the playhead line's x and the empty state |
| `ui/AdrWindow.cpp` (record cycle) | `adr_cycle.rs` | Rehearse / Record / Play decisions, stop/finish timer, guide + beeps plan, fresh take clips, take alignment (resample → `lynx-engine-i`'s `DialogueAlign::align` → `warp`) |
| `ui/AdrWindow.cpp` (engine side) | `adr_engine.rs` | `EngineCycle` applies the cycle behind `AudioEngine`; `SongEngine` is the concrete implementation over `lynx-core`'s `Song` + `AdrSession` (transport, record options, insert arming, loop/mode, guide routing, beeps channel and clips, restore); `collect_plan` groups fresh recorded clips into takes |
| `ui/AdrWindow.cpp` (align thread) | `adr_align.rs` | the align job, the guide / take clip choice and its span, the aligned take's install plan, offline run, 24-bit mono WAV write/read, `beep_wav`, and `AlignWorker` (std::thread: spawn, progress channel, cancel flag, join) behind `AlignHost` |
| `ui/AdrWindow.cpp` (`alignTake` file + refusal) | `adr_align.rs` | `align_refusal_text` ("Align to the guide": choose the guide insert first, else no guide clip over the cue — the C++ picks on the insert alone), `aligned_wav_folder` (recording folder, else the ADR cache), `aligned_wav_path` / `nonexistent_wav` (JUCE `getNonexistentChildFile`, unlegalised), `aligned_status_text` ("Aligned: {0}" / "The alignment failed") |
| `ui/VideoTracks.cpp` (`VideoLanesView`) | `video_lanes.rs` | `contentHeight`, `laneHeight`, `laneTop`, `secondsAt`, `xOf`, `hitAt`, `hasVideo`, `videoFileFor` |
| `ui/VideoTracks.cpp` (lanes) | `video_lanes_edit.rs` | import placement and project rate, move/trim/divider drag, delete, mute, track name/colour, hints, extracting a video's sound as a playlist audio clip |
| `ui/VideoTracks.cpp` (export) | `video_export.rs` | export clip, stream-copy / H.264 / MPEG-4 attempts, ffmpeg arguments, `run_mux` behind `MuxProcessHost` / `MuxProcess` |
| `ui/VideoPlayerView.cpp` | `video_player_view.rs` | typed time and frame rate, seconds ↔ 100 ns, start/end type-in, video extensions |
| `ui/VideoPlayerView.cpp` (editor) | `video_player_editor.rs` | decoder size fit, frame step and arrow keys, seek, Play / Pause / Stop, status line, locate button, surface message, load, detached size, adding the sound track as a playlist clip |
| `ui/VideoMedia.cpp` (`scaleBgra`) | `video_media.rs` | scaling decoded BGRA frames |
| `ui/VideoMedia.cpp` (cache / frames) | `video_media_state.rs` | probe cache, sound-track cache and extraction, messages, `FrameDecoder` source/size/request state and decisions, behind `DecoderHost` |
| `ui/VideoMedia.cpp` (ffmpeg) | `video_ffmpeg.rs` | command line, process state, frame queue, seek, late frames, teardown, behind `ProcessHost` / `Process` |
| video UI decisions | `video_editor_ui.rs` | surface message, locate button, status line, picture fit and decoder size, seek ticks, overlay shapes, thumbnail strip layout/index/args, track/lane/player menus, file patterns |
| `ui/VideoTracks.cpp` (thumbnails) | `video_thumbs.rs` | `ThumbStrip` generation: native reader coarse-to-fine passes (stride 8→4→2→1, 240-read cap, seek target), the ffmpeg whole-strip path stopping at a short frame, scaled BGRA slots with monotone `ready`, the per-path strip cache, `thumbAt` nearest-decoded, and `waitForThumbnails` polling, behind `ThumbHost` / `ThumbReader` |

## Reused (not ported again)

Checked every `lynx-*` crate first:

- `lynx-core-j::tempo_map::TempoMap` and `lynx-core-j::video_player` (Video Player model and instrument).
- `lynx-engine-i::dialogue_align` (`core/DialogueAlign`; `lynx-core-j` did not have it when checked).
- `lynx-core::{adr, videotime, song::video}` (ADR and video-track value types).

`lynx-core-j` gained overlapping modules while the earlier batches ran (concurrent work); this
crate still uses only its public `tempo_map` and `video_player` API.

## Host glue (not ported)

JUCE drawing and windowing: widgets, layout, menus, cursors, the video surface and windows, the
file choosers, thumbnails and overlay painting. Documented host traits: `DecoderHost` (system
decoder, ffmpeg, WAV writers), `ProcessHost` / `Process` (spawning, stdout, kill), `MuxProcessHost`
/ `MuxProcess` (ffmpeg mux, output file), `CycleHost` (engine transport and song edits),
`AlignHost` (file write, installing the take), `TakeAudio` (the sample library). The engine's own
transport, sample library, threads and JUCE objects stay in the host.

## Tests

`cargo test -p lynx-ui-p` (128 tests at the last full run, plus the `alignTake` refusal / WAV-path tests). From `tests/Video174dTests.inc`:
`video174d_dialogue_alignment` (ADR align path, fake take-audio host) and
`video174d_player_clock_follows_the_tempo` (`lynx-core-j` instrument, fake host song).
`video174d_tempo_map`, and the `tests/VideoPlayer165Tests.inc` cases, are covered by
`lynx-core-j`'s tests. The rest are edge-case tests of the ported UI logic: the media cache,
frame decisions, the ffmpeg process with a fake process, the record cycle with a fake engine and
with the concrete `AdrEngine`, the align worker (done / cancel / fail), the beep and take WAV
round trips, export attempts and the mux process host, drags, imports, ranges, picture fit,
overlay geometry, thumbnails and menus. The Video Player editor's decisions and the extracted audio clip
have their own edge-case tests (fit, seeks, transport, status line, surface message, clip placement and
overlap). The ADR tests also cover the guide / take clip choice and span, the aligned take's install
plan, grouping fresh recorded clips into takes, record-arm and monitoring edges, and a take with a
constant timing drift aligned back.

## Remaining

- The host's real decoders and ffmpeg processes (the state machines are here; the OS/process
  I/O is the host's).
- The JUCE editors, surface, menus, windows, thumbnails and overlay painting that consume
  `video_editor_ui`'s data.
- The AudioEngine wiring around `AdrEngine` (its transport and song edits are modelled on
  `lynx-core`'s `Song`), and the UI side of the align worker (it polls and applies the WAV).
- Video mux execution: the arguments and attempt order are here; the real ffmpeg is the host's.
