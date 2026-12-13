# LYNX SHARE in Rust

This workspace is the Rust port of LYNX SHARE, kept behaviour-compatible with the C++ reference
tree in the parent directory. See `PORTING.md` for the rules and `PORTING_MATRIX.md` for scope.

```sh
cargo test --workspace        # the port's tests
cargo build --release         # all crates
```

The C++ reference suite is the oracle:

```sh
rust/scripts/cpp-baseline.sh          # build + run the C++ tests
rust/scripts/parity.sh               # run both suites, logs in rust/parity-logs/
```
