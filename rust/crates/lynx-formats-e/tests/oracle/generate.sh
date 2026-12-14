#!/usr/bin/env bash
# Regenerates the C++ oracle vectors for lynx-formats-e from the real C++ sources.
#
#   tests/data/tempo_map_oracle_vectors.txt        (tests/tempo_map_oracle.rs)
#   tests/data/dawproject_windows_oracle_vectors.txt (tests/windows_oracle.rs)
#   tests/golden_laws.txt                            (tests/golden_laws.rs)
#
# The structs and one-line laws are sliced VERBATIM from the C++ tree at generation time
# (into temp headers), so the harness can never drift from the source it checks:
#   src/core/DawProject.cpp : TempoMap, Pass + passesOf, Win, Scope, Law,
#                             gainOfVolume, panOfValue, ticksOf
#   src/core/Song.h         : ppq, meterUnit, maxFaderGain, minTempo/maxTempo, valueFromTempo
#   src/core/Song.cpp       : faderPosition
#   golden laws (golden_slices.h, same pattern, in their real namespaces):
#   src/core/DynamicsSuite.cpp/.h : dyn helpers (logMap/logValue/lin/pick/ratioLaw*),
#                             crest + sentry laws (enums/constants from the header)
#   src/core/FacetEq.cpp/.h       : facet laws, Shape/slopes/Placement
#   src/core/AlsDevices.cpp/.h    : alsdev eq8 laws (root2, Eq8Mode)
#   src/core/AlsDevicesLot2.cpp   : alsdev sentry*Value laws (+ unit helper)
# The golden sweep itself is a fixed grid (v = k/256, k = 0..256), no PRNG.
# The Imp method bodies that touch Song/Clip objects are transcribed in the harness .cpp
# files (each cites its C++ lines). Needs: g++ with C++17. No network, no extra libraries.
#
# Determinism: the tempo/windows harnesses use a fixed-seed splitmix64 PRNG (golden laws use
# a fixed grid) and all print exact bit patterns,
# so the output is byte-for-byte reproducible — except for libm results (log/exp/pow), which
# can differ by an ULP between libm implementations; regenerate on the platform class you
# test on if a vector ever differs there. Built -O2 -fno-fast-math without -march=native for
# the same reason (no FMA contraction beyond the baseline).
set -euo pipefail

HERE=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
CRATE=$(cd "$HERE/../.." && pwd)
ROOT=$(cd "$CRATE/../../.." && pwd)
CXX=${CXX:-g++}
command -v "$CXX" >/dev/null || { echo "g++ not found (set CXX)" >&2; exit 1; }

TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT

# slice FILE START_REGEX END_REGEX: first block whose first line matches START_REGEX, through
# the first following line matching END_REGEX, inclusive.
slice() {
    awk -v s="$2" -v e="$3" '$0 ~ s { f = 1 } f { print } f && $0 ~ e { exit }' "$1"
}

DAW="$ROOT/src/core/DawProject.cpp"
SONGH="$ROOT/src/core/Song.h"
SONGCPP="$ROOT/src/core/Song.cpp"
DYN="$ROOT/src/core/DynamicsSuite.cpp"
DYNH="$ROOT/src/core/DynamicsSuite.h"
FACET="$ROOT/src/core/FacetEq.cpp"
FACETH="$ROOT/src/core/FacetEq.h"
ALS="$ROOT/src/core/AlsDevices.cpp"
ALSH="$ROOT/src/core/AlsDevices.h"
ALS2="$ROOT/src/core/AlsDevicesLot2.cpp"
for f in "$DAW" "$SONGH" "$SONGCPP" "$DYN" "$DYNH" "$FACET" "$FACETH" "$ALS" "$ALSH" "$ALS2"; do
    [ -f "$f" ] || { echo "missing C++ source: $f" >&2; exit 1; }
done

# line_of FILE REGEX: first line number matching REGEX.
line_of() {
    grep -n "$2" "$1" | head -1 | cut -d: -f1
}
# grep_after FILE FROM_LINE REGEX: first line at/after FROM_LINE matching REGEX.
grep_after() {
    awk -v from="$2" -v s="$3" 'NR >= from && $0 ~ s { print; exit }' "$1"
}
# slice_after FILE FROM_LINE START_REGEX END_REGEX: like slice, searching from FROM_LINE.
slice_after() {
    awk -v from="$2" -v s="$3" -v e="$4" 'NR >= from && $0 ~ s { f = 1 } f { print } f && $0 ~ e { exit }' "$1"
}

{
    echo '#pragma once'
    echo '#include <algorithm>'
    echo '#include <cmath>'
    echo '#include <cstdint>'
    echo '#include <string>'
    echo '#include <vector>'
    grep -m1 '^constexpr int ppq' "$SONGH"
    grep -m1 '^std::int64_t ticksOf' "$DAW"
    slice "$DAW" '^struct TempoMap' '^\};'
    slice "$DAW" '^struct Pass' '^\};'
    slice "$DAW" '^std::vector<Pass> passesOf' '^\}'
    slice "$DAW" '^struct Win' '^\};'
    slice "$DAW" '^struct Scope' '^\};'
    grep -m1 '^enum class Law' "$DAW"
    slice "$DAW" '^double gainOfVolume' '^\}'
    slice "$DAW" '^double panOfValue' '^\}'
    slice "$SONGH" '^constexpr int meterUnit' '^\}'
    grep -m1 '^constexpr float maxFaderGain' "$SONGH"
    grep -m1 '^constexpr double minTempo' "$SONGH"
    grep -m1 '^inline float valueFromTempo' "$SONGH"
    slice "$SONGCPP" '^float faderPosition' '^\}'
} > "$TMP/oracle_slices.h"

# --- golden laws -------------------------------------------------------------
# Each law is sliced into its real namespace (crest/sentry share names like thresholdDb).
CREST0=$(line_of "$DYN" '^namespace crest')
SENTRY0=$(line_of "$DYN" '^namespace sentry')
{
    echo '#pragma once'
    echo '#include <algorithm>'
    echo '#include <array>'
    echo '#include <cmath>'
    echo '#include <cstdint>'
    echo 'namespace lynx { namespace dyn {'
    echo 'namespace {'
    grep -m1 '^inline double logMap' "$DYN"
    grep -m1 '^inline float logValue' "$DYN"
    grep -m1 '^inline double lin' "$DYN"
    grep -m1 '^inline int pick' "$DYN"
    grep -m1 '^double ratioLaw' "$DYN"
    grep -m1 '^float ratioLawValue' "$DYN"
    echo '}'
    echo 'namespace crest {'
    slice "$DYNH" '^enum class Style \{ clean' 'mastering \};'
    grep -m1 '^constexpr int styles = 11' "$DYNH"
    for pat in '^float styleValue' '^float voicingValue' '^double thresholdDb' '^double ratioOf' \
               '^float ratioValue' '^double kneeDb' '^double rangeDb' '^double attackMs' \
               '^float attackValue' '^double releaseMs' '^float releaseValue' '^double holdMs' \
               '^float holdValue' '^double lookaheadMs' '^double trimDb'; do
        grep_after "$DYN" "$CREST0" "$pat"
    done
    slice_after "$DYN" "$CREST0" '^double maxLookaheadMs' '^\}'
    echo '}'
    echo 'namespace sentry {'
    slice "$DYNH" '^enum class Style \{ classic' 'upward \};'
    grep -m1 '^constexpr int styles = 5' "$DYNH"
    for pat in '^float styleValue' '^double thresholdDb' '^double ratioOf' '^double rangeDb' \
               '^double attackMs' '^double releaseMs' '^double holdMs' '^double kneeDb' \
               '^double lookaheadMs' '^double filterHz' '^float filterValue' \
               '^double upThresholdDb' '^double upRatioOf'; do
        grep_after "$DYN" "$SENTRY0" "$pat"
    done
    echo 'namespace {'
    slice_after "$DYN" "$SENTRY0" '^struct StyleDef' '^\};'
    slice_after "$DYN" "$SENTRY0" '^constexpr StyleDef styleDefs' '^\};'
    echo '}'
    grep_after "$DYN" "$SENTRY0" '^double hysteresisDb'
    echo '}'
    echo '} }'
    echo 'namespace lynx { namespace facet {'
    grep -m1 '^enum class Shape' "$FACETH"
    grep -m1 '^constexpr std::array<int, 9> slopes' "$FACETH"
    grep -m1 '^enum class Placement' "$FACETH"
    grep -m1 '^constexpr int placementCount' "$FACETH"
    slice "$FACET" '^float shapeValue' '^\}'
    for pat in '^double hz \(float' '^float hzValue' '^double gainDb' '^float gainValue' \
               '^double q \(float' '^float qValue' '^int slopeDb' '^double outputDb' \
               '^double rangeDb' '^float rangeValue' '^double thresholdDb' '^float thresholdValue' \
               '^double attackMs' '^double releaseMs' '^float placementValue'; do
        grep_after "$FACET" 1 "$pat"
    done
    slice "$FACET" '^float slopeValue' '^\}'
    echo '} }'
    echo 'namespace lynx { namespace alsdev {'
    grep -m1 '^constexpr double root2' "$ALS"
    grep -m1 '^enum class Eq8Mode' "$ALSH"
    slice "$ALS" '^double eq8CutSectionScale' '^\}'
    slice "$ALS" '^double eq8ShelfCookbookQ' '^\}'
    slice "$ALS" '^double eq8AdaptiveQ' '^\}'
    echo 'namespace {'
    grep -m1 '^float unit' "$ALS2"
    echo '}'
    slice "$ALS" '^double facetQUnclamped' '^\}'
    grep_after "$ALS" 1 '^double facetQ \('
    grep_after "$ALS2" 1 '^float sentryAttackValue'
    grep_after "$ALS2" 1 '^float sentryHoldValue'
    grep_after "$ALS2" 1 '^float sentryReleaseValue'
    echo '} }'
} > "$TMP/golden_slices.h"

FLAGS=(-std=c++17 -O2 -fno-fast-math -Wall -Wextra -I"$TMP")
"$CXX" "${FLAGS[@]}" "$HERE/tempo_map_oracle.cpp" -o "$TMP/tempo_map_oracle"
"$CXX" "${FLAGS[@]}" "$HERE/dawproject_windows_oracle.cpp" -o "$TMP/dawproject_windows_oracle"
"$CXX" "${FLAGS[@]}" "$HERE/golden_laws.cpp" -o "$TMP/golden_laws"

mkdir -p "$CRATE/tests/data"
"$TMP/tempo_map_oracle" > "$CRATE/tests/data/tempo_map_oracle_vectors.txt"
"$TMP/dawproject_windows_oracle" > "$CRATE/tests/data/dawproject_windows_oracle_vectors.txt"
"$TMP/golden_laws" > "$CRATE/tests/golden_laws.txt"
echo "wrote $CRATE/tests/data/tempo_map_oracle_vectors.txt"
echo "wrote $CRATE/tests/data/dawproject_windows_oracle_vectors.txt"
echo "wrote $CRATE/tests/golden_laws.txt"
