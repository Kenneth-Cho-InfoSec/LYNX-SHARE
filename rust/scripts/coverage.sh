#!/usr/bin/env bash
# Approximate porting coverage: a C++ file counts as covered when a Rust module with the same
# base name (ignoring case, '_' and '-') exists in rust/crates. Reports files and C++ lines per area.
set -uo pipefail
root=$(cd "$(dirname "$0")/../.." && pwd)
cd "$root"

declare -A ported
while IFS= read -r -d '' f; do
  stem=$(basename "${f%.rs}" | tr '[:upper:]' '[:lower:]' | tr -d '_-')
  ported[$stem]=1
done < <(find rust/crates -name '*.rs' -print0)

declare -A total_files total_lines done_files done_lines
for area in src/core src/engine src/ui src/platform src/plugin src/bridge src/flp; do
  total_files[$area]=0; total_lines[$area]=0; done_files[$area]=0; done_lines[$area]=0
  while IFS= read -r -d '' f; do
    case "$f" in *.cpp|*.h|*.mm) ;; *) continue ;; esac
    stem=$(basename "${f%.*}" | tr '[:upper:]' '[:lower:]' | tr -d '_-')
    lines=$(wc -l < "$f")
    total_files[$area]=$((total_files[$area]+1))
    total_lines[$area]=$((total_lines[$area]+lines))
    if [ -n "${ported[$stem]:-}" ]; then
      done_files[$area]=$((done_files[$area]+1))
      done_lines[$area]=$((done_lines[$area]+lines))
    fi
  done < <(find "$area" -type f -print0)
done

printf '%-14s %12s %12s %8s\n' area files lines coverage
tf=0; tl=0; df=0; dl=0
for area in src/core src/engine src/ui src/platform src/plugin src/bridge src/flp; do
  pct=0; [ "${total_lines[$area]}" -gt 0 ] && pct=$(( 100 * ${done_lines[$area]} / ${total_lines[$area]} ))
  printf '%-14s %5d/%-6d %5d/%-6d %7d%%\n' "$area" "${done_files[$area]}" "${total_files[$area]}" \
    "${done_lines[$area]}" "${total_lines[$area]}" "$pct"
  tf=$((tf+total_files[$area])); tl=$((tl+total_lines[$area]))
  df=$((df+done_files[$area])); dl=$((dl+done_lines[$area]))
done
pct=0; [ "$tl" -gt 0 ] && pct=$(( 100 * dl / tl ))
printf '%-14s %5d/%-6d %5d/%-6d %7d%%\n' TOTAL "$df" "$tf" "$dl" "$tl" "$pct"
