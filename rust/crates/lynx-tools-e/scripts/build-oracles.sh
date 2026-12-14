#!/usr/bin/env bash
# Builds the C++ oracle binaries of the tools in this crate that have no CMake target of their own
# (morphinerender, bassdrumrender), against the already-built build-cpp/liblynx_core.a, so their
# cross-language parity tests run instead of being skipped.
#
# Usage: crates/lynx-tools-e/scripts/build-oracles.sh
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../../../.." && pwd) # LYNX-SHARE
build="$root/build-cpp"

if [ ! -f "$build/liblynx_core.a" ]; then
    echo "build-cpp/liblynx_core.a is missing: build the C++ tree first (cmake --build build-cpp)" >&2
    exit 1
fi

CXX=${CXX:-g++}
libs=(
    "$build/liblynx_core.a"
    "$build/libpocketpy.a"
    "$build/liblynx_ysfx.a"
    -ldl
    "$build/libmonocypher.a"
    "$build/liblibxmp_lite.a"
    "$build/liblame_encoder.a"
    "$build/libwavpack_decoder.a"
    "$build/libvorbis_decoder.a"
    -lpthread
)

build_tool() {
    local tool=$1
    local out="$build/$tool"
    local src="$root/tools/$tool.cpp"
    if [ -x "$out" ] && [ "$out" -nt "$src" ]; then
        echo "$tool: up to date"
        return
    fi
    echo "$tool: building"
    "$CXX" -std=c++20 -O2 -I"$root/src" "$src" "${libs[@]}" -o "$out"
}

build_tool morphinerender
build_tool bassdrumrender
build_tool wavetravellerrender
