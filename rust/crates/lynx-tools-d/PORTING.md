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

### `gmsrender` (`tools/gmsrender.cpp`)

- `src/bin/gmsrender.rs` parses the same arguments (`blk=`, `bpm=`, `maxpoly=`, `songpos=`,
  `nofx`, `note=start,key,initVol,finalVol,finalPan,pitchCents[,release]`) and writes
  interleaved stereo float32 samples.
- Uses `lynx-editors`'s `gms::render_reference` (the port of `lynx::gms::renderReference`).
- Tests (`tests/gmsrender.rs`): the reference output (byte-for-byte against the engine),
  the `nofx` option, the usage (2) and unusable-state (1) exit codes, and a cross-language
  parity test against the C++ binary built from `tools/gmsrender.cpp` when one is available
  (`GMSRENDER_CPP` or `build-cpp/gmsrender`; max sample difference < 1e-6, the same order as
  `lynx-editors`'s golden test, since the two f32 engines are not bit-exact):

```sh
g++ -std=c++20 -O2 -Isrc tools/gmsrender.cpp build-cpp/liblynx_core.a \
    build-cpp/libpocketpy.a build-cpp/liblynx_ysfx.a -ldl build-cpp/libmonocypher.a \
    build-cpp/liblibxmp_lite.a build-cpp/liblame_encoder.a build-cpp/libwavpack_decoder.a \
    build-cpp/libvorbis_decoder.a -lpthread -ldl -o build-cpp/gmsrender
```

### `wavetravellerrender` (`tools/wavetravellerrender.cpp`)

- `src/bin/wavetravellerrender.rs` parses the same arguments (`channels`, `length`,
  `rate`, `tempo`, `taps`, `frames`, `out.f32`, `on=frame,key,vol,pan,cents[,initPan]`,
  `off=frame,note`) and reads the same planar float32 sample. `WT_DUMP=<key>` prints
  the patch's wave and volume tables with `%.9g`, as the C++ tool does.
- Uses `lynx-ui-k`'s Wave Traveller engine (`parse_state`, `sample_from`,
  `render_reference`).
- Tests (`tests/wavetravellerrender.rs`): deterministic output, the usage (2) and
  unparsed-state (1) exit codes, and a cross-language parity test that compares the
  output bytes and the `WT_DUMP` text with the C++ binary when one is available
  (`WAVETRAVELLERRENDER_CPP` or `build-cpp/wavetravellerrender`).

To build the C++ oracle:

```sh
g++ -std=c++20 -O2 -Isrc tools/wavetravellerrender.cpp build-cpp/liblynx_core.a \
    build-cpp/libpocketpy.a build-cpp/libwavpack_decoder.a build-cpp/libvorbis_decoder.a \
    build-cpp/liblame_encoder.a build-cpp/libmonocypher.a -lpthread -ldl \
    -o build-cpp/wavetravellerrender
```

### `dx10render` (`tools/dx10render.cpp`)

- `src/bin/dx10render.rs` parses the same arguments (`blk=`, `maxpoly=`, `tick=`, `ppq=`,
  `tempo=`, `note=start,key,initVol,finalVol,finalPan,pitchOffset[,release]`) and writes
  interleaved stereo float32 samples.
- `src/dx10.rs` is the reference engine half of `core/Dx10.cpp`: the 22 raw parameters, the
  per-voice FM pair and envelope, voice stealing, the plugin voice processor
  (`lynx-dsp-e`'s `fl_voice_processor`), and `render_reference`. The `Instrument` wrapper, the
  mailbox and the live pitch / slide paths stay in the C++.
- Tests (`tests/dx10render.rs`): the usage (2) and unusable-state (1) exit codes, determinism
  with event / tick splitting, a golden of the C++ reference model's first samples, and a
  byte-for-byte parity test against the C++ binary when one is available
  (`DX10RENDER_CPP` or `build-cpp/dx10render`). Unit tests (`src/dx10.rs`): state versions, every
  knob's normalisation, the snapshot block boundary, empty renders, block-size independence,
  release decay in the tail, polyphony stealing and which voice the steal takes.

To build the C++ oracle:

```sh
g++ -std=c++20 -O2 -Isrc tools/dx10render.cpp build-cpp/liblynx_core.a \
    -lpthread -ldl -o build-cpp/dx10render
```

### `loop_accuracy` (`tools/loop_accuracy.cpp`)

- `src/bin/loop_accuracy.rs` keeps the tool's options (`--legacy`, `--list`, `--filter=`,
  `--sweep`, `--tempo-sweep`), its per-item lines and its KEY / TEMPO / WHOLE BEATS tables.
- `src/loop_analysis.rs` is `core/LoopAnalysis.cpp`: the tempo detector (band flux, pulse
  comb, loop-length candidates, backbeat octave walk, refinement), the key detector
  (8192-point spectra, HPSS, chroma / bass / start profiles, key profiles and the tonic
  decision), `analyse` and the result text, the `Cache` (stamp keys, insertion order, oldest-half
  trim), the one-line text form, and the worker `Service` (request ordering, queue cap, cache
  hits, pause / throttle) with its `ServiceCallbacks` trait for stat / decode / analysed /
  should-pause. `lynx-platform::loop_info` has the Browser's separate display view.
- `src/loop_corpus.rs` is `tests/LoopCorpus190kx.h`: the deterministic synthetic loops with
  known tempo and key.
- Uses `lynx-ui-e`'s `key_follow`, `preview_tempo` and `lynx-engine-g`'s `tempo_detect` for the
  legacy detectors, as the C++ tool does.
- Unit tests (`src/loop_analysis.rs`): cache stamps and trimming, text round trip, and the
  Service's request order, cache hit, missing file, decode failure, pause, queue cap,
  request after stop, throttle, and re-analysis after a stamp change.
- Tests (`tests/loop_accuracy.rs`): the C++ round-190kx accuracy checks (tempo beats the old
  detector in every class, key beats it and drums get no key, name / ACID first, long files
  left alone, a take that is not a whole number of beats, a one-shot), and an oracle parity
  test of the `--list` output against the C++ binary when one is available
  (`LOOP_ACCURACY_CPP` or `build-cpp/loop_accuracy`).

To build the C++ oracle:

```sh
g++ -std=c++20 -O2 -Isrc -Itests tools/loop_accuracy.cpp build-cpp/liblynx_core.a \
    -lpthread -ldl -o build-cpp/loop_accuracy
```

### `vocodexrender` (`tools/vocodexrender.cpp`)

- `src/bin/vocodexrender.rs` parses the same arguments (`state.bin`, `mod.f32`,
  `car.f32|-`, `own.f32|-`, `out.f32`, `fs`, `block`, `modk=`, `cark=`, `draft=`) and
  writes interleaved stereo float32. The LR-encoding input wiring and the
  `CarIn < 0` silence are the C++ tool's.
- Uses `lynx-dsp-e`'s Vocodex engine (`parse_state`, `Engine::prepare`, `Engine::process`).
- Tests (`tests/vocodexrender.rs`): the reference output (bit-exact against the engine),
  the usage and unusable-state exit codes (both 1), and a cross-language parity test
  that compares the raw output bytes with the C++ binary when one is available
  (`VOCODEXRENDER_CPP` or `build-cpp/vocodexrender`).

To build the C++ oracle:

```sh
g++ -std=c++20 -O2 -Isrc tools/vocodexrender.cpp build-cpp/liblynx_core.a \
    build-cpp/libpocketpy.a build-cpp/liblynx_ysfx.a -ldl build-cpp/libmonocypher.a \
    build-cpp/liblibxmp_lite.a build-cpp/liblame_encoder.a build-cpp/libwavpack_decoder.a \
    build-cpp/libvorbis_decoder.a -lpthread -ldl -o build-cpp/vocodexrender
```

### `lynxtunelab` (`tools/lynxtunelab.cpp`)

- `src/bin/lynxtunelab.rs` parses the same arguments (`retune=`, `humanize=`, `flex=`, `scale=` (0 =
  chromatic), `key=`, `formant=`, `fshift=`, `natvib=`, `range=`, `low=`, `tracking=`, `mix=`, `block=`,
  `rev=` (the hidden Waves-law revision), `ignorevib=`, `p<index>=`, `trace=`, `bench=`), reads the same
  mono-mixed WAV (float32/16/24-bit), renders latency-compensated and prints the same JSON line
  (`latency`, `samples`, `ns_per_sample`, `instructions_per_sample`). Exit codes are the C++ tool's:
  1 for usage / unknown option, 2 for an unreadable input. The one divergence: `bench=` reports
  `instructions_per_sample` as −1.00 (no perf-event counter in this port); the timing itself is real.
- `src/lynx_tune.rs` is `core/LynxTune.{h,cpp}`'s engine half: the 96 named parameters (names,
  defaults, texts), every value law (ranges, retune / speed tapers, throat, breathiness, scale
  transpose, tolerances), the Group-Octaves key map and note-choice rules (`targetNote`,
  `targetNoteKeys`, `noteStatus`), the shared-scale Send/Receive slot, and the `Engine` (YIN tracking
  and TD-PSOLA via `lynx-dsp-e`'s `vocal_pitch`, target choice with hysteresis / tolerance /
  flex-tune, humanize, natural and created vibrato, the make-up shelf, breath noise, the drive
  stage, output trim, the MIDI reference tone and the hidden Waves pass-through law). The `Effect`
  slot wrapper and the Song-traversing `sendScaleToAll` stay in the C++.
- Tests (`tests/lynxtunelab.rs`): the exit codes (1 usage / unknown option — a bare word without `=`
  is skipped, as in the C++ — and 2 unreadable input), the reported latency, the trace meters for a
  note sung 40 cents sharp, silence-in/silence-out, determinism, and a cross-language parity test
  against the C++ binary when one is available (`LYNXTUNELAB_CPP` or `build-cpp/lynxtunelab`; max
  sample difference < 1e-5, float rounding). Unit tests (`src/lynx_tune.rs`) port the round-95
  checks of `tests/LynxTuneTests95.inc` that concern the engine: correction to the scale (and
  chromatic / note-off / key+reference / transpose variants), retune speed and humanize, formant
  preserve / shift, MIDI targets, transparency and the exact dry mix, plus the parameter laws,
  texts, key map and shared scale. (The inc's Newtone, editor-layout and Auto-Tune-substitute
  cases belong to other crates.)

To build the C++ oracle (standalone, per the tool's header):

```sh
g++ -std=c++20 -O2 -ffp-contract=off -Isrc tools/lynxtunelab.cpp src/core/LynxTune.cpp \
    src/core/VocalPitch.cpp -o build-cpp/lynxtunelab
```

## Already ported elsewhere

`flpdump`, `comparewav`, `drumaxxrender`, `fruitkickrender` and `oggdecode` live in
`lynx-tools`; `bassdrumrender`, `morphinerender`, `physmodrender`, `recbench`, `fxrender` and
`fxfuzz` live in `lynx-tools-e`.

## Blocked

Each entry names the missing module that blocks the port. Re-checked
2026-12-14 against the whole workspace: no blocked tool's engine set is
fully ported yet, so none was ported that round (a partial port would not
match the C++ tool's CLI/output). Since then `lynxtunelab` was ported by
carrying its engine here (`src/lynx_tune.rs`, as `dx10render`'s engine was);
the entries below remain blocked on their engines.

- `bankaudit` — `core/BankStates` is in `lynx-pluginmodel`
  (`bankstates::channel_for`) and the `core/Instruments` framework in
  `lynx-instruments`, but no crate registers instrument factories for
  Fruitkick, Plucked, Drumpad or Sakura (`make_instrument` builds only the
  framework kinds). Fruit Kick's DSP exists as `lynx-dsp-f::fruit_kick::
  render_reference`, not as an `Instrument`; the other three engines are
  not ported at all.
- `dwrender` — `lynx-core-g::directwave`/`directwave_state` has the
  state/program/zone model, but the DirectWave voice engine
  (`dw::renderReference`) is not ported.
- `renderwav`, `genfuzz`, `nativebench`, `perfbench`, `alsrender` —
  `lynx-engine::rack_render::RackCore::process` is the serial process body
  with a caller-supplied channel render, but `RackState::build` (the unit
  graph: instrument/effect instances from a `Song`) and effect-slot DSP
  in `process_track` are not ported, and most instrument engines are
  missing (above). The ALS/FLP importers are ported.
- `bankrender`, `flkeysrender`, `granulizerrender`,
  `harmorrender`, `keplerrender`, `minisynthrender`, `ogunrender`,
  `simsynthrender`, `slayerrender`, `tbassrender`, `threeoscrender` — the
  matching instrument engine is not ported. Only state/bank tables exist
  (`lynx-plugin-c`/`lynx-plugin-d` bank modules, `lynx-core-d::flkeys`
  model). Harmor has a state reader in `lynx-dsp-b::harmor` (its header
  states the additive engine is not ported); Harmless does have an engine
  and front-end in `lynx-dsp-b` (`harmless_engine`, `HarmlessInstrument`),
  but `bankrender` also renders DX10 and SimSynth through
  `makeDx10Instrument`/`makeSimSynthInstrument`, which do not exist.
  (`bassdrumrender` and `morphinerender` are ported in `lynx-tools-e`,
  `physmodrender` likewise.)
- `fdelayrender` — `lynx-core-d::fl_exact::fldelay` parses Delay 2/3
  states; the `Delay2Engine`/`Delay3Engine` DSP is not ported.
  `distructorrender` — `lynx-core-d::distructor` parses/serializes
  (`parse`, `parse_module`); the `distructor::Engine` DSP is not ported.
- `ctlaudit`, `ctlwake`, `fxaudit` — the editor-layout surface they drive
  (`plugui::*`, `StateParams`) is now in `lynx-pluginmodel`
  (`pluginlayout`, `effectstate`), but `core/NativeEngines`
  (`instrumentEngines`, `makeChannel`, `newEffect`, `followControl`) is
  not ported (only the Lynx Model slice in `lynx-physmod`), and the
  workspace `makeEffect` factory (`lynx-tools-e::effect_registry`)
  builds only 20 `EffectKind`s, so the audits could not cover the C++
  tools' effect/instrument sets.
- `newtonelab` — `core/NewtoneFx` (`analyseNotes`, `renderEdits`, the
  note edits) is not ported; `VocalPitch` alone does not make the tool.
- `plugexporttest` — needs a VST3/CLAP host loading a real plugin binary
  plus `RackState::build` (above); the export-processor surface in
  `lynx-platform` and `ClapFormat` helpers in `lynx-engine-f` are only
  the metadata halves.
- `jsfx_ref` — the tool renders through the external ysfx library by
  design; the Rust side has only the `JsfxRuntime` trait and host model
  in `lynx-engine-f::jsfx`, with no ysfx-backed runtime implementation.
