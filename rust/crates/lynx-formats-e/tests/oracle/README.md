# C++ oracle generator (lynx-formats-e)

Reproducible generator for the differential test vectors in `../data/` and the golden
laws table. The Rust tests (`../tempo_map_oracle.rs`, `../windows_oracle.rs`,
`../golden_laws.rs`) compare f64/f32 results bit-for-bit against these vectors; the
vectors come from compiling the real C++ implementations.

## Regenerate

```sh
tests/oracle/generate.sh        # needs g++ (C++17); CXX=/path/to/g++ to override
cargo test -p lynx-formats-e    # from rust/
```

Writes:

- `../data/tempo_map_oracle_vectors.txt` — `TempoMap` (`secondsAt`, `beatAt`,
  `secondsOfSegment`, and the `TempoAutomation` import loop behind `from_points`),
  1500 cases per kind.
- `../data/dawproject_windows_oracle_vectors.txt` — the `dawproject_windows` laws
  (scope conversion, clip-window expansion, point windows, notes bounds and pattern
  geometry, warp cleaning, audio geometry, `mapValue`, the signature first-point rule).
- `../golden_laws.txt` — every Crest / Sentry / Facet / EQ8 parameter law over the fixed
  257-point sweep `v = k/256` (63 rows; the harness `golden_laws.cpp` fixes each row's
  input transform, mirroring `law_bits` in `../golden_laws.rs`).

## How it stays honest

`generate.sh` slices the structs and one-line laws **verbatim** from the C++ tree at
generation time into a temp `oracle_slices.h` — `TempoMap`, `Pass`/`passesOf`, `Win`,
`Scope`, `Law`, `gainOfVolume`, `panOfValue`, `ticksOf` from `src/core/DawProject.cpp`;
`ppq`, `meterUnit`, `maxFaderGain`, `minTempo`/`maxTempo`, `valueFromTempo` from
`src/core/Song.h`; `faderPosition` from `src/core/Song.cpp`. Nothing is hand-copied, so a
C++ change flows into the vectors on the next regeneration (and the Rust test then fails
until the port is updated — that is the point).

The golden laws use the same pattern in a second temp header, sliced into their real
namespaces (`dyn::crest`, `dyn::sentry`, `lynx::facet`, `alsdev` — the names collide
across namespaces, so the wrapping matters): the `dyn` helpers (`logMap`, `logValue`,
`lin`, `pick`, `ratioLaw`, `ratioLawValue`) and crest/sentry laws from
`DynamicsSuite.cpp` (enums/constants from `DynamicsSuite.h`, searched from each
namespace's start line so same-named functions slice from the right block; sentry's
`styleDefs` table for `hysteresisDb`), facet laws from `FacetEq.cpp` (enums/constants
from `FacetEq.h`), and alsdev EQ8 laws from `AlsDevices.cpp` (`root2`, `Eq8Mode` from
the header) plus sentry attack/hold/release values from `AlsDevicesLot2.cpp`. No
prebuilt archive is linked any more (the old `/tmp/law_sweep.cpp` + `build-cpp/*.a`
route is gone); regeneration of `../golden_laws.txt` is byte-identical to the committed
file (md5 `7ca262653f233370e63b3f6ee17d3ed9` at commit time).

The Imp bodies that operate on Song/Clip objects cannot be sliced (they need the whole
engine), so each harness transcribes them step for step with the Song-side types replaced
by plain output structs, citing the C++ lines:

- `tempo_map_oracle.cpp`: the `TempoAutomation` import loop (`DawProject.cpp` 2215-2229).
- `dawproject_windows_oracle.cpp`: `toBeats`/`spanBeats` (714-718), `readClip` window loop
  (1412-1428), `readPoints` window match (1793-1798), `readNotes` bounds (1459-1472) and
  clip geometry (1507-1527), warp cleaning (1651-1677) and content end (1710), `readAudio`
  clip geometry (1711-1744), `mapValue` (1747-1759), `finishSignatures` rule (2037-2041).

## Determinism

The tempo/windows harnesses drive cases from a fixed-seed splitmix64 PRNG (no `<random>`,
no clock, no `rand()`); the golden harness uses the fixed sweep grid. All print f64/f32 as
exact bit patterns and are built `-O2 -fno-fast-math` without `-march=native`. Re-running
`generate.sh` reproduces all files byte-for-byte on the same platform class. Caveat: `log`/`exp`/`pow` are libm calls; a different libm may differ by an
ULP on rare inputs, in which case regenerate on the testing platform and commit the result.

## Line formats

Whitespace-separated; f64 = 16 hex digits of the bit pattern, f32 = 8, integers decimal,
bools 0/1, names `-` for empty. Kinds:

- tempo: `sec|beat <map> <probe> <want>`, `seg <bpm> <linear> <bpmEnd> <beats> <want>`,
  `from <seconds> <base> <n> <raw...> <outN> <beat bpm...>` where `<map>` is
  `<baseBits> <n> (<beatBits> <bpmBits> <linear>)...`.
- windows: `scope <map> <bpm> <seconds> <top> <t> <d> <toBeats> <spanBeats>`;
  `expand <wins> <tb> <duration> <playStart> <loop> <loopStart> <loopEnd> <fadeIn>
  <fadeOut> <enabled> <name> <hasColour> <colour> <wins>` (`<wins>` = `<n> (<off> <from>
  <to> <fadeIn> <fadeOut> <muted> <name> <colour>)...`);
  `point <wins> <t> <value> <linear> <num> <den> <has> <beat> <value>`;
  `notesb <n> (<t> <span>)... <wins> <lo> <hi> <shift>`;
  `patgeom <n> (<t> <span>)... <wins> <outN> (<start> <length> <offset> <muted>)...`;
  `warp <n> (<sec> <beat>)... <seconds> <bpm> <warpN> (<sec> <beat>)... <b0> <single>
  <contentEnd>`;
  `audiogeom <wins> <b0> <contentEnd> <outN> (<start> <length> <offset> <offsetFracBits>
  <fadeIn> <fadeOut> <muted>)...`;
  `mapv <law> <min> <max> <targetUnit> <v> <unit> <resultBits>` (law 0-4 = fader/pan/range/
  tempo/signature, unit 0-5 = `"" linear decibel percent normalized hertz`);
  `siginit <beat> <num> <den> <has> <outNum> <outDen>`.
- golden: `<law-name> <257 values>` per row, each `%016llx` (f32 bits zero-extended, f64
  bits, or the plain int value for `facet.slope_db`).
