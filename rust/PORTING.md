# LYNX SHARE Rust port

The original C++ sources stay untouched in `../src`, `../tests`, `../server`. This workspace is a
file-by-file port, keeping the same module names and public behaviour so the C++ test suite can be
used as the reference oracle.

## Rules

- One Rust module per original C++ translation unit, same name (for example `src/core/Adr.cpp` ->
  `crates/lynx-core/src/adr.rs`). Keep the original comments that explain behaviour.
- No `unsafe` unless the C++ did something Rust cannot express safely; document why.
- Every ported module gets unit tests derived from the C++ tests (`tests/*Tests.inc`) or from the
  original implementation's edge cases. Tests must be runnable with `cargo test`.
- Do not edit another crate's files. Do not modify the C++ tree.
- Floating point: keep the same operation order as the C++ (`f32` vs `f64` exactly as in the source);
  the audio engines are bit-exact by design.
- Track progress in `PORTING_STATUS.md` at the workspace root: `ported`, `tested`, `remaining`.
