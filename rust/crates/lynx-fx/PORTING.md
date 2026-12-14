# lynx-fx porting notes

Rust ports of the C++ effect engines in `src/core`. Every ported engine is checked
bit-for-bit against the original C++ (compiled from this repository and run as an
oracle) by deterministic golden vectors committed in the module's tests.

## Ported

| C++ file | Rust module | Notes |
|---|---|---|
| `DelphiMath.{h,cpp}` | `delphi_math` | The Delphi run time's Exp / Ln / SinCos / Sinh / Power / Tanh, shared by the legacy effects. |
| `FlLegacyFx.{h,cpp}` | `fl_legacy_fx` | Phase Inverter, Center, Bass Boost, 7 Band EQ, Delay (v1): state readers, parameter mapping, value texts and all five engines plus their `Effect` wrappers. |
| `ChorusFx.{h,cpp}` | `chorus_fx` | Fruity Chorus, Hyper Chorus and Vintage Chorus: state readers, parameter mapping, value texts, the three engines and their `Effect` wrappers. |
| `EmphasizerFx.{h,cpp}` | `emphasizer_fx` | The look-ahead limiter engine, state reader, parameter mapping, value texts and the `Effect` wrapper (512-frame calls, FL's warm-up). |
| `EquoFx.{h,cpp}` | `equo_fx` | EQUO: state reader/serializer, send insert, parameter mapping, texts, the 31-band morphing engine with its resampler, motion smoother and `Effect` wrapper (send output through the `Effect` trait). |
| `MultibandDelayFx.{h,cpp}` | `multiband_delay_fx` | Multiband Delay: state reader/serializer, engine values, parameter mapping, texts, the 16-band crossover (IIR and linear-phase FFT), delay/feedback/pan stages, high pass and comp/sat/clip stage, and the `Effect` wrapper. |
| `ConvolverFx.{h,cpp}` | `convolver_fx` | State/IR/audio decode, kernel building (EQ curve + resample), the convolution engine/process path, blob pack/unpack, parameter mapping/texts and the `Effect` wrapper. |
| `ChannelMiscFx.{h,cpp}` | `channel_misc_fx` | Note-tracking helpers (pan/mod/chord), echo settings/id helpers, and the note-echo processor used by channel misc. |
| `PocketFx.{h,cpp}`, `PocketTape.h` | `pocket_fx` | Pocket Distortion, Limiter Classic, Limiter, Leveller, Gate, Trance Delay, Tape Delay, and FLM's Tape loop. |
| `PocketFxA.cpp`, `PocketGrid.h` | `pocket_fx_a` | Pocket Autoduck, Chorus, Spacer, Stereoizer, and the song-tick grid (`TickGrid`). |
| `PocketFxB.cpp` | `pocket_fx_b` | Pocket Wow & Flutter, Phaser, Flanger and Tremolo. |
| `PocketFxC.cpp`, `SpreaderEngine.h` | `pocket_fx_c` | Pocket Waveshaper, Compressor and Spreader (FL's Spreader engine reproduced locally: the `lynx-dsp-c` copy is private). |
| `PocketFxD.cpp` | `pocket_fx_d` | Pocket Comb Filter, Multiband Compressor and Tape Stop. |
| `PocketFxE.cpp` | `pocket_fx_e` | Pocket EQ, Graphic EQ and Filter. |
| `MixSuite.cpp` text laws | `mixsuite` | Ridge Strip, Glow Leveler and Hush De-esser parameter texts (`param_text` with `StripKind`). |
| `FruityPhaser.cpp` text | `phaserfx` | Fruity Phaser's parameter text and sweep law. |
| `PocketSuperSaw.{h,cpp}` | `pocket_super_saw` | FLM parameter numbers/defaults, knob laws, wave tables, parameter texts, the automatable table, FLM→channel conversion, the sounding `Engine` (voices, ladder filter, arpeggiator, distortion/delay, host slide/mod-wheel/pitch-bend), `renderReference`, and the instrument wrapper (on plain values, not `ChannelDef` atomics). `HostSlide` reproduced locally in `pocket_super_saw::host_slide`. |

Reused from `lynx-dsp`: `effects::{Effect, EffectParams, EffectInfo}`,
`denormals::ScopedFlushDenormals`, `ildsp_math::expf`.

## Not ported here

These need types that live with the engine crate's song model (`Song`,
`EffectSlot`, `ChannelMisc`, `NoteEvent`), not just DSP:

- `ChorusFx`: `chorusFromFl`, `numberChorusInstances`, and the `Song`-based FL import
  helpers. `chorusControls` is ported.
- `FlmEffects`, `FlmNoteFx`, `FlExtraFx` (the clock / tuner UI parts),
  `MaximusFx` (wraps `HarmlessFx`), `HarmlessFx`, `Vfx*`, `VisualFx`,
  `EdisonFx`, `NewtoneFx`, `ToxicFx`, `HardcoreFx`, `DistructorFx`,
  `StereoFx`, `EmphasisFx` (needs `EmphasisEngine`), `FruityBasicFx`.
- `ChannelMiscFx` song-model wrappers that depend on engine-side `Song`/channel
  ownership (the DSP note-echo/tracking helpers are ported).

## Notes

- `StereoFx` and `ToxicFx` were already ported in `lynx-dsp-c` and are not duplicated here.

- The engines reproduce the plug-ins' SSE modes. On x86-64 the Rust port sets MXCSR
  exactly like the C++ (`CsrMode`), so the golden vectors match bit for bit. On other
  architectures the mode is a no-op and results may differ in the last bits.
- `fl_legacy_fx` runs the x87 kernels in `f64` (the x87's 64-bit mantissa, round to
  nearest), as the C++ does with `long double` under a 64-bit control word.
- `ChorusFx`'s Hyper Chorus reproduces the engine's math library (`crtSin`,
  `crtPow2f`) and its per-sample parameter smoothing; Vintage Chorus uses the fused
  multiply-add the engine selects on FMA processors (`f64::mul_add`).
