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

## Tools (`lynx-tools-e`)

- `fxfuzz` ports `tools/fxfuzz.cpp`: the registry-backed fuzzer and the `--replay` `sscanf`
  parser (` [%d]=%f%n`). Tests cover the parser's `%d` / `%f` edges, every available effect at
  extreme parameters and unusual sample rates, and the CLI's invalid-source, unknown-kind and
  missing-argument paths.
- `bankaudit` renders the ported `Instrument`s (fruitkick, drumaxx, drumsynth). Plucked, drumpad
  and sakura stay unavailable: only their state readers and parameter tables are ported, not a
  render engine. The per-tool backlog is `crates/lynx-tools-e/blocked.md`.

## Cryptography (`lynx-engine-d::live_crypto`)

The C++ uses Monocypher. The Rust port uses the RustCrypto crates `argon2`, `blake2`,
`chacha20poly1305`, plus `curve25519-dalek` and `getrandom`:

- `derive`: Argon2id v1.3, 8 MiB, 3 passes, 1 lane, fixed salt
  `LYNX SHARE live session salt v1`, then BLAKE2b-256 keyed with the domains
  `session key:<room>` and `relay room token`.
- Frames: XChaCha20-Poly1305 (24-byte nonce, 16-byte tag, AD
  `LYNX SHARE live session v1`), with the tag stored before the ciphertext as in the C++.
- Host identity: Monocypher's EdDSA is **not** RFC 8032 Ed25519. It hashes with BLAKE2b
  instead of SHA-512, so `ed25519-dalek` cannot verify a Monocypher signature. The port
  composes `curve25519-dalek`'s group/scalar arithmetic with `blake2` exactly as Monocypher
  does (clamped BLAKE2b-512 seed expansion, deterministic nonce, `S = h*a + r`).

Risk: the identity is a composition of audited primitives rather than one audited
signature crate. The tests pin it with vectors produced by the C++ implementation,
and both directions (Rust frame opened by C++, C++ frame opened by Rust) were checked
during the port.
