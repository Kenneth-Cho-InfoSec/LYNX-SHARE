# lynx-tools-d porting notes

Ports of the C++ developer tools in `tools/` that the crates this package depends on can
already support. Each binary keeps the C++ tool's command line, output text and exit codes.

## Ported

### `poizonerender` (`tools/poizonerender.cpp`)

- `src/bin/poizonerender.rs` parses the same arguments (`blk=`, `bpm=`, `maxpoly=`, `panlaw`,
  `note=start,key,initVol,finalVol,finalPan,pitchCents[,release]`) and writes interleaved stereo
  float32 samples.
- Uses `lynx-dsp-b`'s `poi_zone::render_reference`, the port of `lynx::poizone::renderReference`.
- Tests (`tests/poizonerender.rs`): the reference output, the usage (2) and unusable-state (1)
  exit codes, and a cross-language parity test that compares the raw output bytes with the C++
  binary when one is available (`POIZONERENDER_CPP` or `build-cpp/poizonerender`).

To build the C++ oracle (it is not part of the CMake tools target):

```sh
g++ -std=c++20 -O2 -Isrc tools/poizonerender.cpp build-cpp/liblynx_core.a \
    -lpthread -ldl -o build-cpp/poizonerender
```

### `modrender` (`tools/modrender.cpp`)

- `src/bin/modrender.rs` parses the same arguments (`--rate`, `--mix`,
  `--interp nearest|linear|spline`, in pairs after the output path) and writes
  the same 16-bit stereo WAV, the song once, plus the `<out.wav>: NN.NN s` line.
- Uses `lynx-xmp`'s port of libxmp-lite (`Context`, `play_frame`,
  `get_frame_info`), checking `loop_count` before appending each frame exactly
  like the C++ tool.
- Tests (`tests/modrender.rs`): WAV shape / determinism / stdout line, the usage
  (2) and cannot-load (1) exit codes, and a cross-language parity test against
  the C++ binary compiled from `tools/modrender.cpp` with
  `build-cpp/liblibxmp_lite.a` when present (length within 5%, waveform
  correlation > 0.9 — the same tolerances as `lynx-xmp`'s own parity test,
  since the Rust mixer is f32 where libxmp uses integer accumulators).

### `toxicrender` (`tools/toxicrender.cpp`)

- `src/bin/toxicrender.rs` parses the same arguments (`blk=`, `bpm=`, `maxpoly=`,
  `nofx`, `note=start,key,initVol,finalVol,finalPan,pitchCents[,release]`) and
  writes interleaved stereo float32.
- Uses `lynx-dsp-b`'s `toxic::render_reference`.
- Tests (`tests/toxicrender.rs`): the reference output, the usage (2) and
  unusable-state (1) exit codes, and a byte-for-byte parity test against
  `build-cpp/toxicrender` when built:

```sh
g++ -std=c++20 -O2 -Isrc tools/toxicrender.cpp build-cpp/liblynx_core.a \
    -lpthread -ldl -o build-cpp/toxicrender
```

## Already ported elsewhere

`flpdump` and `comparewav` live in `lynx-tools`; `bassdrumrender`,
`morphinerender`, `physmodrender` and `recbench` live in `lynx-tools-e`.

## Blocked

Each entry names the missing or broken module that blocks the port.

- `oggdecode` — `lynx-codecs-b` has the Ogg Vorbis port, but its test suite still fails
  (`cargo test -p lynx-codecs-b`: `seek_across_chained_links` fails, and PCM parity is only
  within `1e-3` of C++/stb). Porting the tool on top would print a hash of non-bit-exact
  samples, so it waits for that decoder to be fixed.
- `bankaudit` — `core/BankStates` is now in `lynx-pluginmodel`
  (`bankstates::channel_for`) and the `core/Instruments` framework in
  `lynx-instruments` (trait + `make_instrument` registry), but the Plucked,
  Drumpad and Sakura instrument engines those bank entries render through are
  not ported in any crate yet (Fruit Kick's is, in `lynx-dsp-f`), so a port
  could not render three of the four documented kinds like the C++ tool.
- `fruitkickrender`, `drumaxxrender` — `lynx-dsp-f::fruit_kick::render_reference` and
  `lynx-dsp-f::drumaxx::render_reference` are both ported, but the `lynx-dsp-f` crate currently
  does not compile (`drumaxx.rs:867:31`: `if cnt as f64 < x`). Fixing that crate is outside
  this package.
- `gmsrender` — `lynx-editors::gms::render_reference` is ported and golden-vector matched, but
  the `lynx-editors` crate currently does not compile (`pianorolltools.rs:3230` uses `gen`, a
  reserved keyword in Rust 2024). Fixing that crate is outside this package.
- `dwrender` — `lynx-core-g::directwave` has the state/program/zone model, but the DirectWave
  voice engine (`dw::renderReference`) is not ported.
- `renderwav`, `genfuzz`, `nativebench`, `perfbench` — `core/RackRenderer` and the instrument
  engines are not ported (the worker pool and time stretch are).
- `bankrender`, `dx10render`, `flkeysrender`, `granulizerrender`,
  `harmorrender`, `keplerrender`, `minisynthrender`, `ogunrender`, `simsynthrender`,
  `slayerrender`, `tbassrender`, `threeoscrender`, `vocodexrender`,
  `wavetravellerrender` — the matching instrument engine is not ported.
  (`bassdrumrender` and `morphinerender` are ported in `lynx-tools-e`,
  `physmodrender` likewise; `fruitkickrender`, `drumaxxrender`, and `gmsrender`
  are listed separately above.)
- `fdelayrender` (`core/FruityDelay` engine), `distructorrender` (`core/DistructorFx`),
  `fxrender` / `fxfuzz` (`core/FabFilterStates`, `core/Effects`) — those effects engines are not
  ported.
- `ctlaudit`, `ctlwake`, `fxaudit` — `core/NativeEngines` is not ported.
- `alsrender` — `core/RackRenderer` is not ported (the ALS import parts are).
- `loop_accuracy` — `core/KeyFollow`, `core/LoopAnalysis` and `core/TempoDetect` are not ported
  (only the display text helpers are).
- `lynxtunelab` (`core/VocalPitch`), `newtonelab` (`core/NewtoneFx` + the instrument framework) —
  those engines are not ported.
- `plugexporttest` — the plugin export processor / CLAP format are not ported.
- `jsfx_ref` — needs the external ysfx library; no Rust JSFX engine is ported.
- `physmodrender` — ported in `lynx-tools-e` (on `lynx-physmod`).
- `recbench` — the take stream and WAV take writer are ported, so it could be ported, but its
  whole report is timing / instruction-count / page-fault measurements that differ on every run
  and between implementations; it has no deterministic output to compare.
