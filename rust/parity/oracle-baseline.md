# C++ oracle baseline

- Reference commit: `5f001d3` (LYNX SHARE 0.1.34 beta), fork `Kenneth-Cho-InfoSec/LYNX-SHARE`.
- Build: `cmake -S . -B build-cpp -DCMAKE_BUILD_TYPE=Release -DLYNX_BUILD_APP=OFF -DLYNX_BUILD_TOOLS=ON -DLYNX_BUILD_TESTS=ON`
- Full run: `build-cpp/lynx_tests` on 2026-12-13.

```
4967 tests in 872.8 s
7702012 checks, 0 failures
EXIT:0
```

Every Rust module is expected to reproduce the checks of its matching `tests/*Tests.inc` file
(index in `test-index.tsv`). Run a subset with `rust/scripts/oracle.sh <substring>`.
