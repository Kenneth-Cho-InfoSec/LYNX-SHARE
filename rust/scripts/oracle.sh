#!/usr/bin/env bash
# Run the already-built C++ reference suite with an optional --filter substring.
set -euo pipefail
root=$(cd "$(dirname "$0")/../.." && pwd)
bin="$root/build-cpp/lynx_tests"
[ -x "$bin" ] || { echo "build the oracle first: rust/scripts/cpp-baseline.sh" >&2; exit 1; }
if [ $# -gt 0 ]; then exec "$bin" --filter "$*"; else exec "$bin"; fi
