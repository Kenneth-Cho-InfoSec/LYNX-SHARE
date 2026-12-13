# Parity testing

`test-index.tsv` maps every C++ test to the `tests/*Tests.inc` file it came from (4,682 cases,
generated with `grep`). To check a ported module against the oracle:

```sh
rust/scripts/oracle.sh adr_            # all C++ tests whose name contains "adr_"
grep -i '^Adr' parity/test-index.tsv   # find the matching C++ test names
cargo test -p lynx-core adr            # the Rust side
```

The C++ suite is built once with `rust/scripts/cpp-baseline.sh`. Its full baseline run is
`build-cpp/lynx_tests` (4,967 registered cases including the remote/playlist groups).
