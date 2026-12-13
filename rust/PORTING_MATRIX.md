# Porting matrix (inventory)

Reference tree: `/home/kenneth/LYNX-SHARE` at 0.1.34 beta. Counts are files / C++ lines.

| Area | Crate | Files | Lines | Notes |
|------|-------|-------|-------|-------|
| `src/core` | lynx-core, lynx-dsp, lynx-formats | 1072 | 515094 | model, instruments, effects, importers |
| `src/engine` | lynx-engine | 149 | 78937 | playback, rendering, recording, stretch |
| `src/ui` | lynx-platform | 457 | 512911 | JUCE widgets + pure logic |
| `src/platform` | lynx-platform | 25 | 6324 | OS layer |
| `src/plugin` | lynx-platform | 9 | 1393 | VST3/CLAP/LV2 hosting |
| `src/bridge` | lynx-platform | 1 | 145 | 32-bit bridge |
| `src/flp` | lynx-formats | 4 | 3534 | FL Studio project reader/writer |
| `tests` | all | 892 | 227728 | C++ reference suite (884 `*.inc`) |
| `server` | (not ported) | 21 | - | deployment config, not application code |

The C++ reference suite is the oracle: `lynx_tests --list` enumerates the cases and
`lynx_tests --filter a,b` runs a subset. A module counts as ported only when its Rust
implementation compiles and its parity tests pass.
