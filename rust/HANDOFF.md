# Handoff: LYNX-SHARE Rust port

## Current state (labelled)

- **Totals (rust/scripts/coverage.sh, 2026-12-14 17:05Z):** 1,630 C++ files / 1,067,297 lines.
  **Ported: 928/1,630 files (57%), 500,669/1,067,297 lines (46%).**
- **Area coverage:** src/core 612/1017 (60%), src/engine 86/149 (63%), src/ui 192/426 (29%), src/platform 25/25 (100%), src/plugin 8/8 (100%), src/bridge 1/1 (100%), src/flp 4/4 (100%).
- **Stubs:** none. Grep for `todo!()`, `unimplemented!()`, `panic!("not implemented")`, `TODO`, `FIXME`, `stub` finds only prose, comments, a `stub` variable and the parity audit's own fixtures.
- **Rust workspace:** 70 workspace members under `rust/crates`.
- **Git:** `origin` = https://github.com/Kenneth-Cho-InfoSec/LYNX-SHARE.git; last pushed checkpoint `7bd04ea`; many changed/untracked paths in the worktree, not yet pushed.
- **Workspace build: broken.** Per-crate sweep 17:00-17:05Z: 31 OK, 39 FAIL across 70 members.

## Recent progress (each was a per-crate, test-gated batch)

- `lynx-pluginmodel`: Maximus/Vocodex state parsing switched to the real `lynx-core-d` parsers (fixed a latent bug that rejected every Maximus state).
- `lynx-ui-f`: slot drag hit-testing/ghost/hint/message, GatePattern/BandLevelMenu, PEQ editor view (104 tests).
- `lynx-instruments`: Sampler/Synth wiring, new DrumInstrument + ControllerInstrument, 26 tests.
- `lynx-dsp`: ParametricEqFl/Linear PEQ (7 new tests), FlVoiceSettings/VoiceLimit in `lynx-dsp-e`, DrumaxxInstrument in `lynx-dsp-f`, `lynx-core` ScoreLog + noteedit snap/paint helpers.
- `lynx-core-d/e`: flsytrus fix, plugin_substitutes global registry + state readers (freshAir/autoTune/soundtoys).
- `lynx-formats-d`: new RIFF/WAVE reader (PCM 8/16/24/32, float 32/64).
- `lynx-bridge`/`lynx-bridge-b`: Bridge32Main portable surface, bridge-b worker/pipe tests, shm edge tests.
- Many UI crates gained small pure-logic modules (ui-i range_state/point_state, ui-m menus, ui-n performance_meter, ui-c delete_fade, ui-h synth_panel, platform-e clip_grid/last_tweaked/master_looks, core-e plugin_substitutes readers, engine-f GlobalFixedBlock, plugin-d wiring, sawer/dsp-b compile fixes).
- `lynx-editors`: gms compile blockers fixed (wavetable index overflow, float literals, chained borrows).

## Known remaining blockers (fix first)

Snapshot, per-crate sweep of all 70 workspace members, 2026-12-14 17:00-17:05Z. Another session is editing `rust/crates` and `Cargo.toml` concurrently, so this set changes between runs; re-run before acting.

Only 4 crates have errors in their own code; the other 35 failing members fail through dependencies:

- `lynx-fx`: `E0689` x2 (`crates/lynx-fx/src/mixsuite.rs:350`).
- `lynx-effect-registry`: `E0425` (`crates/lynx-effect-registry/src/lib.rs:3774`, missing `vocoder_param_text`).
- `lynx-platform`: `E0308` (`crates/lynx-platform/src/speech_dialog.rs:171`).
- `lynx-codecs-b`: `E0308` x2 (`crates/lynx-codecs-b/src/lib.rs:456`).

An earlier sweep 30 minutes before gave 49 OK / 20 FAIL with a different root set (`lynx-tools`, `lynx-engine-host`, `lynx-dsp-b`, `lynx-physmod`, `lynx-ui-d`, `lynx-ui-o`, `lynx-core-f`, `lynx-engine-h`, `lynx-dsp-d`, `lynx-plugin-d`, ...), so treat the list as a snapshot, not complete.

## Outstanding port work (largest gaps)

Unported lines: `src/ui` 344,782, `src/core` 193,392, `src/engine` 28,454. Top 10 unported C++ files by line count (excluding data tables like `src/ui/i18n/*.h` and `LogoData.h`):

1. `src/ui/PlaylistComponent.cpp` (20,036)
2. `src/ui/PianoRollComponent.cpp` (9,244)
3. `src/core/RackRenderer.cpp` (9,236)
4. `src/ui/BrowserComponent.cpp` (8,218)
5. `src/core/Harmor.cpp` (7,134)
6. `src/core/SytrusEngine.cpp` (5,723)
7. `src/ui/ChannelRackComponent.cpp` (5,360)
8. `src/core/WavetableSynth.cpp` (4,617)
9. `src/ui/ClipGridComponent.cpp` (4,484)
10. `src/core/Ogun.cpp` (4,469)

Runners-up: `SlicexEditor.cpp` (4,170), `EchoSuite.cpp` (4,153), `Toolbar.cpp` (4,135), `RackEditor.cpp` (4,090), `LynxVerbs.cpp` (3,930). Every area now has at least one covered file, including `src/bridge` (1/1, 145 lines).

## How to continue

1. Get `cargo test --workspace` green (fix the blockers listed above); do not push until it is.
2. Keep 64 subagents alive, one per crate slice, no stubs/todo!(), each crate's tests green; re-task immediately when idle.
3. Then push a green checkpoint to the `Kenneth-Cho-InfoSec` fork.
4. Use `rust/scripts/coverage.sh` and `rust/PORTING_STATUS.md` for status; port remaining C++ files from coverage gaps.

A copy-paste spawn prompt for the 64-subagent harness is in `rust/scripts/SPAWN64_PROMPT.md`.
