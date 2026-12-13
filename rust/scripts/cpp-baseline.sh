#!/usr/bin/env bash
# Build and run the C++ reference suite (the oracle for the Rust port).
set -euo pipefail
root=$(cd "$(dirname "$0")/../.." && pwd)
cd "$root"
cmake -S . -B build-cpp -DCMAKE_BUILD_TYPE=Release \
  -DLYNX_BUILD_APP=OFF -DLYNX_BUILD_TOOLS=OFF -DLYNX_BUILD_TESTS=ON
cmake --build build-cpp -j"$(nproc)" --target lynx_tests
# Optional first argument: a --filter list, e.g. ./rust/scripts/cpp-baseline.sh Adr,Video
args=()
if [ $# -gt 0 ]; then args=(--filter "$1"); fi
./build-cpp/lynx_tests "${args[@]}"
