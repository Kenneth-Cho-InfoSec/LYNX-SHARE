#!/usr/bin/env bash
# Lists every cfg-gated OS block in the Rust tree with its file:line, so the
# branches a Linux runner never compiles are visible.
#
#   rust/scripts/check-cfg.sh            # the list + a summary per OS
#   rust/scripts/check-cfg.sh --count    # only the summary
#
# Matches #[cfg(...)] attributes and cfg!(...) uses that mention target_os or
# windows (the OS branches), plus unix / macos / linux when given as target_os.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root"

pattern='#\[cfg\([^]]*(target_os|windows|unix)|cfg!\([^)]*(target_os|windows|unix)'

list="$(grep -rnE "$pattern" crates --include='*.rs' || true)"

if [[ "${1:-}" != "--count" ]]; then
    if [[ -z "$list" ]]; then
        echo "no cfg-gated OS blocks"
    else
        printf '%s\n' "$list"
    fi
    echo
fi

total="$(printf '%s\n' "$list" | grep -c . || true)"
echo "summary: ${total} cfg-gated OS block(s)"
for os in windows macos linux unix; do
    n="$(printf '%s\n' "$list" | grep -cE "target_os = \"$os\"|cfg\\($os\\)|cfg\\(not\\($os\\)|all\\(.*$os|any\\(.*$os" || true)"
    [[ "$n" -gt 0 ]] && echo "  $os: $n"
done
exit 0
