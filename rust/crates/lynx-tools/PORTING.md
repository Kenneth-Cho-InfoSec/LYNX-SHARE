# lynx-tools

One Rust module per C++ tool or shared tool header. Tests are derived from the C++ suite or from
C++ probes compiled against `tools/*.h` and `build-cpp/liblynx_core.a`.

## Shared headers (`tools/*.h`): pure logic 4 of 4

- `WavReader.h` -> `src/wav_reader.rs`: the WAV reader (PCM 8/16/24/32, float, WavPack, Ogg Vorbis,
  MP3), loops and the WAV extras.
- `CtlAudit.h` -> `src/ctl_audit.rs`: `diffDb`, `peak`, `flipped`, `moved`, the pattern defaults and
  the report records. The rendering half (`Player`, `render`, `audit`, `stillDead`) needs the
  instrument engines.
- `CtlWake.h` -> `src/ctl_wake.rs`: hint ids and lookup, the key splitter, the context keys
  (`context`, `pat:` / `set:` / `hint:` / `rand:`), `valuesFrom` and `moveIn`. The wake search
  (`wake`) needs the engines.
- `FxAudit.h` -> `src/fx_audit.rs`: the programme, the measures, `controlsOf`, `valuesToTest`, the
  prerequisite keys and random contexts, the run block loop, the audit sweep, `satisfy` / `variant`
  / `bestMove` and the click check. The effect engine adapter (`makeEffect`) and the tool's report
  remain.

## Binaries

`flpdump`, `comparewav`, `oggdecode`, `modrender`, `bassdrumrender`, `drumaxxrender`,
`fruitkickrender` and `remote_control` are ported. The other render / benchmark tools wait for the
instruments, effects or render graph.
