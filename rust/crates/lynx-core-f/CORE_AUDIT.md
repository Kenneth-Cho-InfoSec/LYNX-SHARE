# Core parity audit

## Method

- Ran `rust/scripts/coverage.sh`: `src/core` is 436/1017 files and 210932/489731 lines "covered" by a same-named Rust module (43%).
- Joined `rust/parity/test-index.tsv` with the `#include "core/X.h"` lines of each `tests/*Tests.inc`, so a module's count is the tests of the suites that include it.
- Ranked the ported modules with 0 or few translated tests and audited the ones this crate owns, plus a small cross-crate sample. This is not exhaustive: the list has dozens of 0-test modules.

Examples from the candidate list (0 translated tests by that join): `Song.h/.cpp`, `ChorusFx.cpp`, `LynxModel.cpp`, `StereoFx.cpp`, `IlFxKit.h`, `EdisonFx.cpp`, `FlLegacyFx.cpp`, `ControllerProfile.cpp`, `ControlSurface.cpp`, `FlVoiceProcessor.h`, `ControllerSession.cpp`, `FruitKick.cpp`, `IldspMath.h`, `WorkerPool.cpp`, `FlPatcher.cpp`, `Performance.cpp`, `FlPluginDb.cpp`, `ToxicFx.cpp`, `Fpc.cpp`, `FlSynths.cpp`, `DelphiMath.cpp`, `MidiSync.cpp`, `FruityVocoder.cpp`, `RenDynamics.h`, `EmphasizerFx.cpp`, `DrumBanks.cpp`, `EmberTape.h`, `PluginDrop.h`, `StrikeShaper.h`, `Patcherize.cpp`, `SpectralCore.h`, `Denormals.h`, `BlockConvolver.h`, `WavPack.cpp`.

## Findings, ranked

### 1. HIGH - FIXED - FPC pad outputs were filtered before feeding stem tracks

- Crate: `lynx-core-f`
- Rust: `src/export_render.rs:219` (`stem_tracks`)
- C++: `src/core/ExportOptions.cpp` `stemTracks` FPC branch (`fpc::read (c.pluginState)` then every `pad.output != 0`)
- Failing input: an FPC kit with one pad whose `output = 2` and no layers (or a muted pad). The C++ adds insert `mixerTrack + 2`; the Rust port used `fpc_channel_pads`, which drops pads without layers / muted pads, so it returned only the channel's own insert.
- Fix: read the kit with `lynx_core_d::fpc::read` and walk `kit.pads` directly. Regression test `export_render::tests::fpc_pad_outputs_feed_stem_tracks`.

### 2. MEDIUM - FIXED - Settings numbers were parsed strictly, not like `std::stoi` / `std::stod`

- Crate: `lynx-core-f`
- Rust: `src/export_options.rs:513` (`parse_prefix`, used by `to_int` / `to_double`)
- C++: `src/core/ExportOptions.cpp` `toInt` / `toDouble` (`std::stoi` / `std::stod`)
- Failing input: `loops=2x` in a saved settings file. C++ reads 2; Rust's `"2x".parse::<i32>()` failed and fell back to the default 1. The same held for `sampleRate=48000 Hz` and `maxTail=0.5s`.
- Fix: read the longest valid numeric prefix, as the C++ does. Regression test `export_options::tests::settings_read_number_prefixes_like_stoi_and_stod`.

### 3. MEDIUM - OPEN - x87 64-bit precision scope is a no-op

- Crate: `lynx-dsp`
- Rust: `src/denormals.rs:35` (`ScopedExtendedPrecision`), `:43` (`control_word`)
- C++: `src/core/Denormals.h` `ScopedExtendedPrecision` (sets control word `0x033F` on Windows x64 GCC and restores it)
- Failing input: on Windows x64 MinGW, a render worker thread starts with x87 precision control `0x027F` (53-bit). The C++ scope changes it to `0x033F` (64-bit) for the render; the Rust scope leaves `0x027F`, so long-double sums in the FL-exact engines round differently and two exports can differ run to run.
- Suggested fix: use stable `core::arch::asm!` under `#[cfg(all(target_os = "windows", target_arch = "x86_64"))]` to `fnstcw`, set `cw | 0x0300`, `fldcw`, and restore on `Drop`; `control_word()` should return the real `fnstcw` value. Keep the documented `LYNX_X87_DEFAULT` escape.

### 4. LOW - OPEN - `BlockConvolver::setKernel` lost its default block size

- Crate: `lynx-dsp`
- Rust: `src/block_convolver.rs:37` (`pub fn set_kernel(&mut self, kernel: &[f32], block: usize)`)
- C++: `src/core/BlockConvolver.h` `setKernel (const std::vector<float>& kernel, int block = 256)`
- Failing input: `convolver.setKernel(kernel)` compiles in C++ (B = 256) but there is no Rust equivalent; callers must pass `256`.
- Suggested fix: add `pub fn set_kernel(&mut self, kernel: &[f32])` with B = 256 and keep the current one as `set_kernel_with_block(&mut self, kernel, block)` (or a small `set_kernel_default` helper).

## Remaining work

- Continue down the 0-test list, starting with the large state readers (`FlpImport`, `AlsImport`, `FlmImport`, `PluginSubstitutes`, `Effects`, `MixSuite`) where a wrong field type or skip would not show without a translated test.
- The x87 finding above is the only cross-crate behaviour difference audited here that is not fixed.
