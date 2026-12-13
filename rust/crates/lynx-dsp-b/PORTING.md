# lynx-dsp-b porting notes

Ports of the instrument engines that `lynx-dsp` does not carry. One module per C++ translation unit,
same base name in snake_case. Each port keeps the C++ float/double types and operation order (the
engines are bit-exact by design).

The C++ tree is the reference: every engine port is checked against golden vectors captured by
building the matching C++ source from `build-cpp/liblynx_core.a` and dumping the output bit patterns.

## Done

### `toxic` (Toxic.{h,cpp}) + `il_fx_kit` (IlFxKit.h)

- `il_fx_kit.rs`: the shared third-party FX primitives Toxic's rack uses - the MSVC CRT float math
  (`powf_crt`, `expf_crt`, `sinf_crt`, `cosf_crt`, `tanf_crt`, the packed `sincos_k`), `LpBiquad`, the
  `Tape` delay line, the `EqBand` cookbook biquad and the `Reverb` plate (comb/all-pass tank with the
  early-reflection taps).
- `toxic/mod.rs`: the 340-parameter state reader, the constructor defaults, the band-limited wave tables
  (128 levels x 256 cubic segments), the 65 536-entry ladder table, the parameter table, the FL wrapper
  (`Plugin`), the wheels/parameter helpers and `render_reference` / `sequencer_events` / `modulated_param`.
- `toxic/fx.rs`: the output rack - distortion + DC blocker, two effect slots (delay, chorus, reverb,
  flanger, phaser, lo-fi), the 8-band EQ and the rack's sleep logic.
- `toxic/engine.rs`: `Osc` (six operators x eight unison lanes, the FM matrix with its one-sample delay,
  Catmull-Rom level ramps), `Voice` and `Engine` (the parameter laws, voice allocation, glide, the 4-pole
  ladder, the step sequencer and arpeggiator, the operator envelopes and the chunk renderer).
- Tests: state parsing, the parameter helpers and seven golden vectors from the C++ engine (default
  patch, chord with releases, edited globals with the chorus/EQ rack, the same state voices-only, 48 kHz,
  and the step sequencer), each compared by output hash, the first samples and per-channel RMS.

### `morphine` (Morphine.{h,cpp})

- `mod.rs`: the Mor0 chunk-tree reader (generators, morph line, envelopes, modulation matrix, the global block
  and its parameter offset), the shared float32-rounding helpers (`f`, `flush`, `py_int`, `py_mod`), `loopmap`,
  the breakpoint evaluator, `rate2`, `morphine_state_usable` / `noise_name` / `param_offset` and
  `render_reference`.
- `noise.rs`: the noise sample WAV reader (mono/stereo, 16-bit or float, loop points) - the same bytes the C++
  loader accepts.
- `fx.rs`: the tape line, overdrive, chorus, delay, reverb (comb/all-pass channels with the DLL's 50 Hz
  high-pass) and the 8-band EQ.
- `engine.rs`: the modulation processor (Eg1-4 + 12-slot matrix), the master ADSR, the four generators (zones,
  frame player, PWM), the coupled-form partial bank with its Catmull-Rom amplitude envelope, the noise player
  and its filter, `Voice` and `Synth`.
- Tests: state parsing plus five golden vectors from the C++ engine (default preset, chord with releases, 48 kHz
  with the rate-change path, edited globals with all effects, mono + glide), each compared by output hash, the
  first samples and per-channel RMS.

### `poi_zone` (PoiZone.{h,cpp})

- `engine.rs`: `Env`, `Lfo`, `Voice` and `Engine` (§1–§4): the parameter mapping, the voice pool
  (1024 voices + padding), poly/mono allocation with glide, the arpeggiator, the oscillators, the
  4-pole filter at 8x oversampling, the one-voice and four-lane renderers (SSE operation order and the
  reversed level write-back), the decimator and the gate.
- `fx.rs`: the 12 kHz shelves, the tape line, chorus, tape delay and the 16-step gate (§5).
- `plugin.rs`: the FL wrapper (`Plugin`, note slots, Final-level tables, chunking, slot removal).
- `mod.rs`: state header / parameter access, the constructor state, the parameter table and the
  MODULATION / PITCH BEND wheels (`wheels_of` / `set_wheel`, kept in the channel's modelParams), and
  `render_reference`.
- `../host_slide.rs`: `HostSlide` and `LiveChannelPitch` (shared by the engines).
- Tests: the parameter/wheel helpers plus six deterministic golden vectors from the C++ engine
  (single voice, FX + unison + two notes with releases, gate + arpeggiator, 48 kHz, pan law A with
  pitch offset, mono + octaver + glide). Each compares the FNV-1a hash of every output sample, the
  first 16 bit patterns and the per-channel RMS.

### `sawer` (Sawer.{h,cpp})

- `engine.rs`: `Voice` and `Engine` - drift/LFO/envelope modulation per voice, saw + sub-saw with hard
  sync, the 4-pole filter with three saturating feedback passes at 6x oversampling, the decimator and the
  DC guard.
- `fx.rs`: tape lines (chorus/delay), phaser, plate reverb and the DC guard.
- `plugin.rs`: the FL wrapper (`Plugin`, slots, note allocation/steal, chunking).
- `mod.rs`: state header / parameter access, constructor defaults, the parameter table and
  `render_reference`.
- Tests: state/parameter helpers, table round-trip and constructor defaults.

## Not ported yet

- The instrument front-end glue (`Instrument` interface, rack state rebuilds, live parameter queue, note
  ownership) of the engines waits for the Rust port of the `core/Instruments.h` framework: this crate has no
  rack / `ChannelDef` yet. The engines, wrappers, state parsing and wheel logic they drive are all here.
- Morphine's noise sample is loaded from a file path (`render_reference`'s `noise_path`); the LYNX own-noise
  mapping (`nativedata`) belongs with the front-end.
- Toxic's built-in wave spectra 2…32 live inside FL's `Toxic Biohazard_x64.dll`; only the sine and the
  state's drawn spectra are available here, so states that select the others render empty (as the C++ does
  when the DLL is absent). The SHA-256 check and the `locateBlock` fallback for other DLL builds are not
  ported; `builtin_spectra` returns the sine only.

## Remaining engines

Harmor (+ HarmorResynth), SytrusEngine, Kepler, Slayer, Harmless, Ogun. Each is thousands of C++
lines; they are ported one per batch. Harmor (7 100 lines) also needs the 3 000-line shared FX rack and,
through `HarmorResynth`, the x87-extended `FlResampler`, so it needs a dedicated multi-file batch.

