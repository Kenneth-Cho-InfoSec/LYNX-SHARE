# lynx-instruments porting notes

Source: `src/core/Instruments.h` and the framework parts of
`src/core/Instruments.cpp`.

## Ported here (engines)

| C++ | Rust |
| --- | --- |
| `SamplerInstrument` (generic part) | `src/sampler.rs` (+ `src/voice.rs` helpers) |
| `SynthInstrument` (generic part) | `src/synth.rs` |
| Synth spectral oscillator: `fftInPlace`, `fillTables`, `updateFrames`, `buildWavetables`, `fastSine`, `polyBlep` | `src/synth.rs` (`Spectral`, `fft_in_place`, `fill_tables`) |
| `DrumInstrument` + `lynxdrums` | `src/drum.rs` |
| `ControllerInstrument`, Envelope/Keyboard Controller data + eval | `src/controller.rs` |

The exotic generator kinds (Sytrus, Harmor, …) still register through
`registry`; `make_instrument` builds the built-ins above (plus Fruity Slicer
via the sampler) and returns `None` for the rest. Drum coefficients follow
`configure`/`set_parameter` immediately instead of the C++ atomic handoff to
the audio thread; a registered factory still wins over the built-ins.

## Ported here

| C++ | Rust |
| --- | --- |
| `Instrument` (the full interface) | `src/instrument.rs` |
| `VoiceShaper`, `vfx::Processor` interface, `ShifterStock` handle | `src/instrument.rs` |
| `KeyOwners`, note identity (`NoteId`, wheel) | `src/instrument.rs` |
| `MidiOutNote`, `HardwareMidi`, `OwnNote`, `PortEvent`, `Prop` | `src/instrument.rs` |
| `SampleData`, `FileMarker`, `LoadedZone`, `samplerGain` | `src/sample.rs` |
| `HostTimeline`, `HostBlockClock`, `HostedKeys`, host offset / latency, render flags | `src/host.rs` |
| `ModCoefficients`/`ModState`, `LfoCoefficients`/`LfoState`, `SvfCoefficients` (TPT SVF + ladder) | `src/modulation.rs` |
| `Noise` | `src/noise.rs` |
| `makeInstrument`, `makeZonedSampler`, the factory registry | `src/registry.rs` |

## Reused, not duplicated

- `lynx-core`: `ChannelDef`, `EngineParam`, `ModEnvelope`, `ChannelLfo`,
  `ClipEnvelope`, `SampleZone`, `SamplerSettings`, the synth parameters
  (`synthparams`, re-exported as `synth_params`).
- `lynx-dsp`: `LiveInput`, `HardwareOutput`.
- `lynx-dsp-b`: its `LiveChannelPitch` is the shape of the C++ `LiveChannelPitch`
  used by instruments (not re-exported here, since the framework does not need
  the type itself).

## Boundaries

The DSP engines are **not** in this crate. `Instrument` is the engine trait;
`registry::register_instrument` lets an engine crate plug in a factory
(`lynx-physmod`'s LYNX Model, the drum/synth/sampler engines of the engine
crates). `make_instrument` returns `Option`: `None` means no engine is
registered, not a silent stub. MIDI Out and Layer are built in because the C++
ones are silent by nature. `make_zoned_sampler` is the same boundary for the
multi-sample sampler.

`vfx::Processor` is `NoteProcessor` (a trait), and `ShifterStock` is an opaque
handle trait, because those implementations live in the VFX and time-stretch
crates.

## Rust shape notes

- A trait cannot hold the C++ private fields, so `Instrument` requires
  `note_identity()` / `note_identity_mut()`; the provided `pitch_bend`,
  `wheel_cents`, note-id setters and `ends_voice` use them.
- `HostTimeline`'s `atomic<double>` fields are `AtomicF64` (f64 bits in an
  `AtomicU64`), since Rust has no `AtomicF64`.
- `host_timeline()` returns an `Arc<HostTimeline>` (a thread-local override or
  the process default) instead of a reference into thread-local storage.
- `SampleData`'s memory-mapped pointers are `Arc<[f32]>` views; the `Arc` is the
  owner of the mapping.
- C++ raw-pointer returns (`auxOutputData`, ...) are `Option<&[f32]>`; the
  `VoiceShaper` / `NoteProcessor` / hardware-IO arguments are trait-object
  references.

## Tests

`tests/framework.rs`:

- ported from `tests/Feat132Tests.inc`: `feat132_sampler_gain_factor`;
- ported from `tests/Latency356teTests.inc`: `latency356te_tick_late`;
- ported from `tests/Issue32cTests.inc`:
  `issue32c_hosted_keys_release_each_held_key_once`;
- ported from `tests/Issues190llTests.inc`: the `tickAt` wrap checks;
- framework unit tests: the trait's default methods, note-id ownership,
  `KeyOwners`, `HostBlockClock`, `SampleData` views, `Noise`, the render flags
  and the registry.

## Tests (engines)

`tests/instruments.rs`: `LynxDrums190syTests.inc` (param tables/ranges/exact
defaults, defaults render bit-identical across triggers, every parameter
moves the sound, Level 0 silences, longer decay rings longer, live
automation), `EnvController162Tests.inc` (velocity input, LFO rate/wave,
maps and modes, ADSR knobs, LYEC v1/v2 round-trip), `Sampler162Tests.inc`
(transpose/fine-tune by measured frequency, zones, gain, channel filter /
filter+pitch envelopes / LFOs / note Mod X-Y), the resampling-stretch read
rate from `tests.cpp`'s `cut_groups_stretch_and_envelope_import`, the clip
volume/pan envelope lane from `ClipEnv190giTests.inc`
(`sampler_clip_envelope_ramps_gain_and_pan`), the clip stretch lane
(`sampler_clip_stretch_lane`, `Instruments.cpp` round 167l), the shared
ADSR's edges (`adsr_edge_cases`), plus synth pitch/bend, the spectral
oscillator (configured harmonic, Nyquist band limiting, evolving-spectrum
decay) and the generator dispatch.

## Remaining work

The exotic generator engines (Sytrus, Harmor, GMS, Model, …) are still
C++-side; they belong in engine crates that register through this framework.
The sampler's FL-specific parts (precomputed effects, Slicer state,
pitch shifter) and the synth's remaining modulation / SIMD lanes remain
engine boundaries, as documented in `src/sampler.rs` / `src/synth.rs`.
The synth's chorus is ported (`KeplerChorus`). The per-voice modulation
coefficients are ported (`src/modulation.rs`: linear/Toxic mod envelopes,
channel LFOs, TPT SVF + ladder, tested in `tests/synth_mod.rs`) and wired into
both `SynthInstrument`'s and the generic sampler voice's 16-sample control
tick (the sampler: channel SVF with open-bypass, cutoff/pitch envelopes,
channel LFOs, a note's own Mod X/Y filter offsets via `notemod`, tested
against `tests.cpp`'s `sampler_channel_filter_darkens_and_bypasses_when_open`).
The sampler's channel porta (quantized FL ticks; a keep-pitch voice glides
its transposition, not its speed) and `slideTo` are ported too, against
`sampler_porta_glides_from_previous_note` /
`slide_notes_glide_without_retrigger`. The synth's own porta is deliberately
*unquantized* (steps straight from the beat knob, `SynthInstrument::glide`),
pinned against `tests.cpp`'s `synth_porta_glides_and_am_modulates`.
Remaining: the sampler's FL native / FL-volume voices (they need the `flvp`
articulators of `lynx-dsp-e`, so they stay a boundary), the host's stepped
slides, the synth's SIMD lanes (documented same samples), and the exotic
engines above. The audio-clip
volume/pan envelope lane (`setNextClipEnvelope` /
`setClipEnvelopes`, 16-sample ramps) and the clip stretch lane
(`setNextClipStretch`, the file read `stretch` times slower, compensated in
keep-pitch mode) are ported in `src/sampler.rs`. Also ported there: the
pitch wheel (`pitchBend`/`bendMul`, unity for clips), sounding voices
following the channel's live pitch (`setChannelPitchNow`, round 190ud,
with the pre-first-call anchor of issue #375), `voiceProperty` (VFX
pitch/pan/velocity/Mod X/Y while a note sounds),
`longestVoiceSeconds`, and the play-position locator over the whole
region (`playPosition`, `tests/Locator190wTests.inc`); a reversed voice
now starts mirrored at the region's end, as C++ reads it. The FLM pad
envelope (`flmPad`, round 190bs, against
`tests/FlmImport190bsTests.inc`'s sampler law: attack/decay/sustain,
Length and hold-lane release, Sample Start) and tempo-ratio following
for warped samples (`setTempoRatio`, issue #187, with the round 190hq
`setSongTempo` step when no renderer calls the hook) are ported too, as
is slice playback (`SliceTable` + the note-on slice selection with the
125-key table, issue #160; the Fruity Slicer configure reads its table
from the plugin state through `fruity_slicer::configure_sampler`).
