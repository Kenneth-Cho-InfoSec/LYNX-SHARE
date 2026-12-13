# Handoff: LYNX-SHARE Rust port

## Current state (labelled)

- **Totals (rust/scripts/coverage.sh, 2026-12-13):** 1,630 C++ files / 1,067,297 lines.
  **Ported: 826/1,630 files (51%), 459,980/1,067,297 lines (43%).**
- **Area coverage:** src/core 517/1017 (53%), src/engine 85/149 (63%), src/ui 187/426 (28%), src/platform 25/25 (100%), src/plugin 8/8 (100%), src/bridge 0/1 (0%), src/flp 4/4 (100%).
- **Rust workspace:** 70 crates under `rust/crates`; ~1,143 `.rs` files in the Rust tree.
- **Git:** `origin` = https://github.com/Kenneth-Cho-InfoSec/LYNX-SHARE.git; last pushed checkpoint `7bd04ea`; **169 changed/untracked paths** in the worktree, not yet pushed.
- **Workspace build: broken.** `cargo test --workspace` cannot pass because of concurrent-edit compile errors in `lynx-core`, `lynx-codecs-c` (missing `crate::dsd`), `lynx-core-d`, `lynx-engine`, `lynx-dsp`. No green workspace test run exists yet.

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

- `crates/lynx-core/src/song/*` — several compile/test errors (markerplan `signature_at`, CowVector/len/iter issues, playlistops `TARGET_PLAYLIST`, modelparams 37-vs-40, trackergrid stale-layout test).
- `crates/lynx-codecs-c` — `unresolved import crate::dsd` (2).
- `crates/lynx-core-d` — 27+ compile errors (flsytrus etc.).
- `crates/lynx-engine/src/rack_render.rs` — borrow errors (E0502), 8.
- `crates/lynx-dsp/src/voicematch.rs` — E0308; `crates/lynx-xmp` render parity test (correlation -0.0027, output 2× C reference amplitude).
- Pre-existing test failures unrelated to the above: `lynx-xmp` `render::matches_the_c_modrender`; `lynx-editors` pianorolltools (2); `lynx-midi` midi_out_device (6).

## Outstanding port work (largest gaps)

- `src/ui` (239 files, 28%) and `src/core` (500 files, 53%): mostly JUCE-host-glue; pure-logic slices are nearly exhausted.
- `src/engine` (64 files, 63%): RackRenderer process core, RenderAhead thread loop, instrument engines.
- `src/bridge` (0/1, 145 lines): not started.
- Process-loop/model work that needs the workspace to build (see blockers above).

## How to continue

1. Get `cargo test --workspace` green (fix the blockers listed above); do not push until it is.
2. Keep 64 subagents alive, one per crate slice, no stubs/todo!(), each crate's tests green; re-task immediately when idle.
3. Then push a green checkpoint to the `Kenneth-Cho-InfoSec` fork.
4. Use `rust/scripts/coverage.sh` and `rust/PORTING_STATUS.md` for status; port remaining C++ files from coverage gaps.

A copy-paste spawn prompt for the 64-subagent harness is in `rust/scripts/SPAWN64_PROMPT.md`.
