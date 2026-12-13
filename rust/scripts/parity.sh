#!/usr/bin/env bash
# Run both suites and keep their logs side by side: the C++ oracle and the Rust port.
set -uo pipefail
root=$(cd "$(dirname "$0")/../.." && pwd)
out="$root/rust/parity-logs"
mkdir -p "$out"
cd "$root"

if [ -x build-cpp/lynx_tests ]; then
  echo "== C++ reference =="
  ./build-cpp/lynx_tests "$@" 2>&1 | tee "$out/cpp.log" | tail -20
else
  echo "C++ reference binary missing: run rust/scripts/cpp-baseline.sh first" >&2
fi

echo "== Rust port =="
(cd rust && cargo test --workspace 2>&1) | tee "$out/rust.log" | tail -30
