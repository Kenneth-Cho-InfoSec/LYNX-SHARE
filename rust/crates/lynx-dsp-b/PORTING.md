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

### `harmless_front` (Harmless.cpp `HarmlessInstrument`, the LYNX front-end)

- `harmless_front.rs`: the `Instrument` glue over the engine - the UI→audio `Mailbox` of `Settings`
  (raw state, compressor preset, tempo, channel pitch), `configure` (state copy with the finite-value
  guard, tempo fallback, compressor state → preset with its same-state cache), `take` / `rebuild`
  (patch derivation, and the rack rebuilt only when its own nine knobs, compressor type, preset pointer
  or rate changed), `prepare`, the live parameter queue (`LiveParamQueue`), the automation table
  (`harmlessEngineParams`, 107 entries) with `findEngineParam` and the stepped 0…1 → raw mapping,
  note identity (`onNoteId` / `offNoteId`), note on/off (the key owner ends only its own note),
  expression / Mod X-Y, channel pitch, slides, FL slide-note voice properties, song-position phase
  jumps, the idle clock render and `render` (FL channel volume/pan recovered from LYNX's gains).
- Tests: default settings, mailbox overwrite/consume, live queue FIFO/full/clear, the sorted parameter
  table and its ranges, configure → take, state sanitising and tempo fallback, the rack rebuild
  decision, automation → dirty → rebuild, channel gain/pan recovery, note ownership, song-position
  jumps and the idle clock.

### `harmless` (Harmless.{h,cpp}, pure-logic surface)

- `harmless.rs`: the `modelParams` constants and layout, the state reader (`harmlessParams`, versions 4…12,
  99/100 knobs, the 7 combos and the Custom colour table with its finite-value guard), FL's untouched
  initial patch (`defaultSettings` → `harmlessDefaultModelParams`) and the sine-bank kernel
  (`bankKernelPlain`, the recurrence x ← c·x − y with the per-lane amplitude ramp).
- Tests: the C++ state-parsing cases (custom table, old version, truncated state), the default patch
  values, and the `Harm190krTests.inc` kernel-vs-one-group-loop comparison over every bank height,
  segment lengths around the control blocks and three carried-over segments.

### `harmless_engine` (Harmless.cpp engine core)

- `harmless_engine.rs`: the derived `Patch` (§1.2…§1.19), the shape / phaser tables and `colourEntry`, the
  amplitude envelope, the voice `Record`, `Note`, unison / portamento / mono-legato / voice stealing and
  `Engine::render` (control blocks, the sine bank, the effects rack, the note mix).
- Tests: the `harmless_engine` C++ case (golden samples of the reference model, then release → idle), the
  level law and pan, the default-patch derivation and the table geometry.

### `sawer` (Sawer.{h,cpp})

- `engine.rs`: `Voice` and `Engine` - drift/LFO/envelope modulation per voice, saw + sub-saw with hard
  sync, the 4-pole filter with three saturating feedback passes at 6x oversampling, the decimator and the
  DC guard.
- `fx.rs`: tape lines (chorus/delay), phaser, plate reverb and the DC guard.
- `plugin.rs`: the FL wrapper (`Plugin`, slots, note allocation/steal, chunking).
- `mod.rs`: state header / parameter access, constructor defaults, the parameter table and
  `render_reference`.
- Tests: state/parameter helpers, table round-trip and constructor defaults.

### `harmor` (Harmor.{h,cpp} + HarmorControls.h, pure-logic surface)

- `harmor.rs`: the 0xD5 state reader (`parse_harmor_state` / `harmor_state_usable`, versions 16+:
  386 part integers, module order, 0x4B combo block, 43 articulators, 26 shaping curves, image tail,
  global block), the version 11…15 upgrade (`harmor_upgrade_state`: 376 insertion, version-11
  smoothing rescale, articulator-33 defaults), `harmorParamOffset` / `harmorCompressorType`, FL's
  parameter numbering and raw ranges (`flParamSlot` / `flParamRange` / `flParamInState` / `flRawOf` /
  `automatable`, tables generated from the C++), the IPP 11-bit exp/ln models, and the
  channel-window control table (`controls` / `control_name`).
- Tests: a constructed current-layout state (offsets, compressor type, absent part), garbage /
  truncated / high-version-word rejection, the old-state upgrade (insertion, smoothing law,
  articulator-33 defaults), FL numbering ranges and half-even rounding, the `HarmorBeta165hTests.inc`
  IPP bit vectors, and the control table shape.

### `harmor_engine` (Harmor.cpp engine core, modulation part) + `harmor_image` + `harmor_resynth`

- `harmor_engine.rs`: the generic point `Curve` (build with all segment shapes 0–12, `shape`,
  `start`/`step`/`valueAt`/`renderAt`/`render`/`constant`), `harmonicPositions`, the articulator
  time envelope (`EnvDef`/`EnvState`: weights, start, global scales, step with arpeggio markers
  and loop/sustain/release stages), `LfoGen` (parametric waveform built from the four knobs),
  and `Art`/`ArtState` (combination modes, constant-map folding into base, env/LFO/map order).
- `harmor_image.rs`: the stored image object (`parse_image`, both plane modes and the
  resynthesis path string), the working `Image` (pixel law, column sampling with loop
  crossfade and interpolation curves 0–6 incl. Catmull-Rom, gain law and `setGainScale`, loop
  setup incl. bug-compatible crossfade fields, per-column `pitchTrack`, `formant` shift) and
  `ImagePos::step` (loop modes 0/1/2 position laws).
- `harmor_resynth.rs`: `ResynthPlanes` / `ResynthOptions` / `SampleData` and `read_wav_mono`'s
  RIFF path (PCM 8/16/24/32, float32, WAVE_FORMAT_EXTENSIBLE sub-format, channel-mean mix).
- Tests (19): curve linear/hold segments and shape goldens (modes 0/3/7/11 precomputed through
  the f32 chain, stored as literals), envelope step sequence and release stage, LFO zero-knob
  geometry, Art constant-map folding and env step, image plane parsing/stride/rejection,
  resynthesis path trimming, column interpolation goldens per interp curve, pixel/gain laws,
  loop setup modes, `ImagePos` modes, pitch-track sanity on a flat plane, zero-shift formant
  identity, WAV conversions per bit depth and stereo-mean mixing.
- Remaining: the derived `Part` (timbre tables, module chain, filters/phaser/prism/blur/clip
  laws) and `Patch` (`buildPatch`, `harmorFallbacks`), the voice `Record`/`Engine` render, and
  resynthesis itself: `analyseResynthesis` needs FL's resampler (`FlResampler`, quality-6
  windowed sinc — ported in `lynx-engine-d`, not a dependency of this crate) and the loader's
  Ogg/WavPack branches. `harmorUsesResynthesis` is ported (uses `parse_image`).

## Not ported yet

- The engines' front-end glue for the C++ `Instrument` interface itself (this crate has no rack / `ChannelDef`;
  `harmless_front` takes the `ChannelDef` fields it reads as arguments). Harmless's LYNX bank presets
  (`HarmlessBank.cpp`) wait for the `LynxBanks` / `Preset` port.
- Morphine's noise sample is loaded from a file path (`render_reference`'s `noise_path`); the LYNX own-noise
  mapping (`nativedata`) belongs with the front-end.
- Toxic's built-in wave spectra 2…32 live inside FL's `Toxic Biohazard_x64.dll`; only the sine and the
  state's drawn spectra are available here, so states that select the others render empty (as the C++ does
  when the DLL is absent). The SHA-256 check and the `locateBlock` fallback for other DLL builds are not
  ported; `builtin_spectra` returns the sine only.

## Remaining engines

Harmor (+ HarmorResynth), SytrusEngine, Kepler, Slayer, Ogun, and the Harmless LYNX bank presets
(`HarmlessBank.cpp`, waiting for `LynxBanks` / `Preset`). Each is thousands of C++
lines; they are ported one per batch. Harmor (7 100 lines) also needs the 3 000-line shared FX rack and,
through `HarmorResynth`, the x87-extended `FlResampler`, so it needs a dedicated multi-file batch.
Its pure-logic surface, modulation core and image core are done (`harmor`, `harmor_engine`,
`harmor_image`, `harmor_resynth` loader); the derived Part/Patch, the Engine render and the
resynthesis analysis remain.

