# Handoff: LYNX-SHARE Rust port

## Current state (labelled)

- **Totals (rust/scripts/coverage.sh, re-verified 2026-12-15T16:12Z):** 1,630 C++ files / 1,067,297 lines.
  **Ported: 1056/1,630 files (65%), 587,905/1,067,297 lines (55%).**
- **Area coverage:** src/core 723/1017 (72%), src/engine 88/149 (64%), src/ui 207/426 (35%), src/platform 25/25 (100%), src/plugin 8/8 (100%), src/bridge 1/1 (100%), src/flp 4/4 (100%).
- **Stubs:** none. Grep for `todo!()`, `unimplemented!()`, `panic!("not implemented")`, `TODO`, `FIXME`, `stub` finds only prose, comments, a `stub` variable and the parity audit's own fixtures.
- **Rust workspace:** 70 workspace members under `rust/crates`.
- **Git:** `origin` = https://github.com/Kenneth-Cho-InfoSec/LYNX-SHARE.git; last pushed checkpoint `7bd04ea`; many changed/untracked paths in the worktree, not yet pushed.
- **Workspace compile state (2026-12-15T16:16:01Z, `TMPDIR=/home/kenneth/.cache/tmp cargo check --workspace`): FAIL, 1 crate.** `lynx-app` (2 errors, both `crates/lynx-app/src/rack.rs`): E0502 cannot borrow `r` as immutable because it is also borrowed as mutable at :572:44 and :583:52 (mutable borrow from :413 `let c = &mut r.chains[ci];`). Unchanged from 16:15Z. Log: `/home/kenneth/.cache/tmp/cargo-check-audit-161603.txt`.
- **Workspace tests: unverified (dated snapshots).** Test logs 2026-12-15 15:27-15:28Z (`/home/kenneth/.cache/tmp/synctest1.txt`, `synctest2.txt`): 2648 passed, 9 failed; 7 since fixed/verified green (see Known remaining blockers) = **2 remaining unverified failures** (`lynx-engine-host` preview_player + sample_library; owning-session test fixes applied but unverified — deps codecs-b/fx/dsp/engine/core green in turn by 16:09Z, latest blocker `lynx-core-d` newtone index error at 16:09:44Z). `lynx-editors` gms_mobile transpose re-verified green 2026-12-15T15:42Z. The 2026-12-14 sweep (31 OK, 39 FAIL) is superseded.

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

Dated snapshots, 2026-12-15 — re-run before acting (another session is editing `rust/crates` concurrently; coverage moved 1023 → 1056 files during these audits):

Known failing tests (synctest1+2, 15:27-15:28Z: 2648 passed, 9 failed). Seven since fixed 2026-12-15 and excluded: `lynx-core-j` `video_tracks::tests::wav_cache_decisions_property`; `lynx-dsp-f` `property_tests::drumaxx::channel_laws`; `lynx-tools` `modrender_matches_cpp_modrender` (full suite green); `lynx-fx` `pocket_super_saw::tests::engine_slide_modwheel_bend_and_porta` (100 passed); `lynx-instruments` both `wired_synth_*` tests (27 passed, C++ oracle assertions); `lynx-editors` `gms_mobile::tests::property_transpose_law_matches_pitch` (**re-verified green 2026-12-15T15:42Z**: `test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 49 filtered out; finished in 0.64s`). Remaining **2 unverified** (re-run 2026-12-15T15:42Z compile-blocked by deps, retried once):

- `lynx-engine-host` `preview_player::tests::loops_and_applies_browser_volume_and_range_fade` (`crates/lynx-engine-host/src/preview_player.rs:314`): left 0.15 right 0.5 (synctest2).
- `lynx-engine-host` `sample_library::tests::wav_decodes_by_extension_and_signature_and_caches` (`crates/lynx-engine-host/src/sample_library.rs:84`): attempt to multiply with overflow (synctest2).

Compile note: direct re-runs 2026-12-15T15:40-15:42Z — `cargo test -p lynx-engine-host` failed to compile twice: `lynx-codecs-b` (46 errors, then 44; E0308/E0425/E0433 `StbError`/E0277) and `lynx-core` (2× E0599 `assign`, e.g. `trackstates.rs:303`). No engine-host test ran. Follow-up `cargo check -p lynx-codecs-b` 2026-12-15T15:43Z: still red, now **2 errors** — E0600 `crates/lynx-codecs-b/src/pushdata.rs:605` (`!` on `Result<(), StbError>`), E0277 `crates/lynx-codecs-b/src/vorbis.rs:1515` (`?` needs `From<()>` for `StbError`); engine-host tests not re-run. Re-checks: 15:44:35Z **1 error** (E0277 `vorbis.rs:1515` only, E0600 fixed); **15:46:17Z `cargo check -p lynx-codecs-b` GREEN**. Engine-host targeted re-run 15:46-15:47Z then blocked by `lynx-dsp-e`: 2× E0308 `crates/lynx-dsp-e/src/vocodex.rs:3385,3386` (chained assignment `mod_buf[...] = mod_buf[...] = left[...]`), retried once still red — no engine-host test ran. Follow-ups: `cargo check -p lynx-dsp-e` 15:48-15:51Z — `vocodex.rs:3385,3386` E0308s fixed; `cargo check -p lynx-codecs-b` **GREEN 2026-12-15T15:52:38Z**. Engine-host targeted re-runs 15:53-15:55Z then blocked successively by mid-edit deps: `lynx-engine` 9→4 errors (check green 15:54:32Z), `lynx-core-g` 4 errors (`gen` keyword/`assign`), `lynx-fx` 2 errors (`cast cannot be followed by a method call`, `crates/lynx-fx/src/pocket_multi_fx.rs:122,127`). Re-checks `cargo check -p lynx-fx` 15:56:15-15:56:56Z unchanged (2 cast errors), then **GREEN 2026-12-15T15:57:44Z**. Engine-host targeted runs 15:57:44-15:58:38Z blocked by `lynx-core-g`: 2× E0599 `no method named assign for Vec<u8>` at `crates/lynx-core-g/src/soundfont_program.rs:246,250` (retried once, still red). Engine-host test fixes applied by owning session remain unverified — no engine-host test ran. Re-check `cargo check -p lynx-core-g` 2026-12-15T15:59:57Z: red via dependency `lynx-dsp` — 18 errors, all `crates/lynx-dsp/src/fruity_delay_bank.rs` (E0499 double-mutable-borrow ×15 at lines 115,143,553-558,569-574,1146-1147; E0502 ×2 at 1003,1146; E0308 at 617); core-g's own soundfont errors not reached. Chain re-check: `cargo check -p lynx-dsp` **GREEN 2026-12-15T16:01:39Z** (35.96s); `cargo check -p lynx-core-g` 16:02:00Z blocked by `lynx-engine` — 4 errors, all `crates/lynx-engine/src/rack_render.rs`: E0428 duplicate `MAX_AUTOMATIONS` :3926, E0433 `ModKind` :2010, E0308 :2029, E0004 `AutomationTargetKind::VcaLevel` :2046. Chain re-check: `cargo check -p lynx-engine` **GREEN 2026-12-15T16:02:50Z** (2.95s); `cargo check -p lynx-core-g` 16:02:51Z red on its own errors — 2× E0599 `assign` for `Vec<u8>` at `crates/lynx-core-g/src/soundfont_program.rs:246,250`. Re-checks blocked by dependency `lynx-core`: 16:03:59Z 3 errors (E0583 missing `lynxextras` module `crates/lynx-core/src/lib.rs:10`, E0432 `extrasdefaults.rs:12`, E0308 `extrasdefaults.rs:165`); **16:05:12-16:06:00Z 2 errors** (E0308 fixed; E0583 + E0432 unchanged); **16:07:39Z 1 error** (E0583 fixed; E0432 `extrasdefaults.rs:12` remained), then `cargo check -p lynx-core` **GREEN 2026-12-15T16:09:14Z** (31.27s); `cargo check -p lynx-core-g` 16:09:44Z blocked by `lynx-core-d` — E0277 `[f64]` indexed by `i32` at `crates/lynx-core-d/src/newtone.rs:925:15` (1 error). Tests not run (gate). Core-g own status not reached. Tests not run (gate). Superseded: 2026-12-14 sweep (31 OK, 39 FAIL).

## Outstanding port work (largest gaps)

Unported lines (2026-12-15 coverage run): `src/ui` 316,682, `src/core` 134,809, `src/engine` 27,901. Top 10 unported C++ files by line count (excluding data tables like `src/ui/i18n/*.h`, `LogoData.h`, `JsfxPackData.h`; `Ogun.cpp` now ported):

1. `src/ui/PianoRollComponent.cpp` (9,244)
2. `src/core/RackRenderer.cpp` (9,236)
3. `src/ui/BrowserComponent.cpp` (8,218)
4. `src/core/SytrusEngine.cpp` (5,723)
5. `src/ui/ChannelRackComponent.cpp` (5,360)
6. `src/core/WavetableSynth.cpp` (4,617)
7. `src/ui/ClipGridComponent.cpp` (4,484)
8. `src/ui/SlicexEditor.cpp` (4,170)
9. `src/core/EchoSuite.cpp` (4,153)
10. `src/ui/Toolbar.cpp` (4,135)

Runners-up: `RackEditor.cpp` (4,090), `LynxVerbs.cpp` (3,930), `SimpleDock.cpp` (3,860), `VisualEditors.cpp` (3,822), `NewtoneEditor.cpp` (3,481).

## How to continue

1. Get `cargo test --workspace` green (fix the blockers listed above); do not push until it is.
2. Keep 64 subagents alive, one per crate slice, no stubs/todo!(), each crate's tests green; re-task immediately when idle.
3. Then push a green checkpoint to the `Kenneth-Cho-InfoSec` fork.
4. Use `rust/scripts/coverage.sh` and `rust/PORTING_STATUS.md` for status; port remaining C++ files from coverage gaps.

A copy-paste spawn prompt for the 64-subagent harness is in `rust/scripts/SPAWN64_PROMPT.md`.
