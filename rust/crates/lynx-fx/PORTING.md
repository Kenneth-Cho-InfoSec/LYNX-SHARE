# lynx-fx porting notes

Rust ports of the C++ effect engines in `src/core`. Every ported engine is checked
bit-for-bit against the original C++ (compiled from this repository and run as an
oracle) by deterministic golden vectors committed in the module's tests.

## Ported

| C++ file | Rust module | Notes |
|---|---|---|
| `DelphiMath.{h,cpp}` | `delphi_math` | The Delphi run time's Exp / Ln / SinCos / Sinh / Power / Tanh, shared by the legacy effects. |
| `FlLegacyFx.{h,cpp}` | `fl_legacy_fx` | Phase Inverter, Center, Bass Boost, 7 Band EQ, Delay (v1): state readers, parameter mapping, value texts and all five engines plus their `Effect` wrappers. |
| `ChorusFx.{h,cpp}` | `chorus_fx` | Fruity Chorus, Hyper Chorus and Vintage Chorus: state readers, parameter mapping, value texts, the three engines and their `Effect` wrappers, plus the FL import glue's pure parts (`chorus_from_fl` returning kind + slot parameters, `number_chorus_instances` over a minimal slot view). |
| `EmphasizerFx.{h,cpp}` | `emphasizer_fx` | The look-ahead limiter engine, state reader, parameter mapping, value texts and the `Effect` wrapper (512-frame calls, FL's warm-up). |
| `EquoFx.{h,cpp}` | `equo_fx` | EQUO: state reader/serializer, send insert, parameter mapping, texts, the 31-band morphing engine with its resampler, motion smoother and `Effect` wrapper (send output through the `Effect` trait). |
| `MultibandDelayFx.{h,cpp}` | `multiband_delay_fx` | Multiband Delay: state reader/serializer, engine values, parameter mapping, texts, the 16-band crossover (IIR and linear-phase FFT), delay/feedback/pan stages, high pass and comp/sat/clip stage, and the `Effect` wrapper. |
| `ConvolverFx.{h,cpp}` | `convolver_fx` | State/IR/audio decode, kernel building (EQ curve + resample), the convolution engine/process path, blob pack/unpack, parameter mapping/texts and the `Effect` wrapper. |
| `ChannelMiscFx.{h,cpp}` | `channel_misc_fx` | Note-tracking helpers (pan/mod/chord), echo settings/id helpers, and the note-echo processor used by channel misc, plus the Song-side Misc pure laws on the minimal views (Levels-adjustment gain/text, adjusted pan/mod/cutoff/resonance, channel gain). |
| `PocketFx.{h,cpp}`, `PocketTape.h` | `pocket_fx` | Pocket Distortion, Limiter Classic, Limiter, Leveller, Gate, Trance Delay, Tape Delay, and FLM's Tape loop. |
| `PocketFxA.cpp`, `PocketGrid.h` | `pocket_fx_a` | Pocket Autoduck, Chorus, Spacer, Stereoizer, and the song-tick grid (`TickGrid`). |
| `PocketFxB.cpp` | `pocket_fx_b` | Pocket Wow & Flutter, Phaser, Flanger and Tremolo. |
| `PocketFxC.cpp`, `SpreaderEngine.h` | `pocket_fx_c` | Pocket Waveshaper, Compressor and Spreader (FL's Spreader engine reproduced locally: the `lynx-dsp-c` copy is private). |
| `PocketFxD.cpp` | `pocket_fx_d` | Pocket Comb Filter, Multiband Compressor and Tape Stop. |
| `PocketFxE.cpp` | `pocket_fx_e` | Pocket EQ, Graphic EQ and Filter. |
| `MixSuite.cpp` text laws | `mixsuite` | Ridge Strip, Glow Leveler, Hush De-esser, Aether, Kiln Channel, Strike Shaper, Diptych, Corrode, Soundboard, Platter, Timeprism, Harmonia, Fret Channel and Shell Channel parameter texts (`param_text` with `StripKind`; value laws reused from `lynx-dsp`). Anvil Bus's texts live with its engine in `lynx-dsp` (`anvil_param_text`). The remaining MixSuite strip's texts (Ember) are not ported yet. |
| `FruityPhaser.cpp` | `phaserfx` | Fruity Phaser: parameter text, sweep law, saved-state parse/serialize, parameter conversion and names, and the audio `Engine`/`Effect` wrapper (4096-entry LFO table, all-pass cascade, feedback). |
| `PocketReverb.cpp` | `pocket_reverb` | Pocket Reverb Classic / Reverb 2 / Reverb: control tables and parameter texts, the pure routing laws (module parameter → plate setter-id maps, DECAY cubing, Reverb 2's tempo-synced `synced_delay`, `id_control`/`scaled`), and the plate/gate audio engines with the three module wrappers (`PocketReverbClassic`, `PocketReverb2`, `PocketReverb`; checked against `PocketReverb190dwTests.inc`: silence/dry, the early-reflection tap law, the decay slope at three rates, tempo delay, extremes). |
| `PocketMultiFx.cpp` | `pocket_multi_fx` | Pocket MultiFX: kind/axis names and parameter texts, the pure laws (kind → engine-type routing, `setParams` reading, the LFO step/fade, delay loop/tap laws, reverb plate settings, LP/HP biquad law, flanger/phaser/panner coefficients, Vox formant blend), and the eight audio engines (`MultiFx`) with the Reeverb 2 engine and host wrapper the Reverb kind hosts (`Reverb2Engine`/`Reverb2Effect`, including the hidden direct-law path of `Parity190lfVerbTests.inc`) — checked against `FlmImport188hTests.inc` and the tick-chunk test of `FlmImport189hTests.inc` — plus the sibling Fruity Reeverb 1 from the same file (`Reverb1Engine`/`Reeverb1Effect`, no early reflections or modulation) and the slot-parameter halves of `reeverb1FromFl`/`reeverb2FromFl` (`reverb1_from_fl`/`reverb2_from_fl`). |
| `FlmEffects.cpp` (pure control laws) | `flm_fx` | FLM's frequency, Q and integer-control laws (`equalizer_hz`, `filter_hz`, `filter_q`, `raw_control`, `tuned_eq_note/hz/octaves`, `retune_value`), the cookbook EQ laws (`bandwidth_term`, `peak_q`, `shelf_slope`, `cookbook_band`) and the Tuned EQ band construction (`tuned_eq_bands`), Pitcher/Pitcher 2's numeric mapping laws (allowed masks, note directions, retune/transpose/reference/tolerance/output-trim), the pocket-copy and legacy-Autoduck laws, the module-type table, and the wrapper Mix/Post Gain scalars. Building `EffectSlot`s (the `map` mapping) is not ported here: it needs the engine-side slot types. |
| `EffectResponse.h` | `effect_response` | The editors' measured pictures: `response_db` (impulse after settling, latency-aligned, DFT magnitude in dB) and `transfer_cycle` (one cycle of a full-scale 93.75 Hz sine). The caller passes the fresh effect instance the C++ builds from the slot. |
| `PocketSuperSaw.{h,cpp}` | `pocket_super_saw` | FLM parameter numbers/defaults, knob laws, wave tables, parameter texts, the automatable table, FLM→channel conversion, the sounding `Engine` (voices, ladder filter, arpeggiator, distortion/delay, host slide/mod-wheel/pitch-bend), `renderReference`, and the instrument wrapper (on plain values, not `ChannelDef` atomics). `HostSlide` reproduced locally in `pocket_super_saw::host_slide`. |

Reused from `lynx-dsp`: `effects::{Effect, EffectParams, EffectInfo}`,
`denormals::ScopedFlushDenormals`, `ildsp_math::expf`.

## Not ported here

These need types that live with the engine crate's song model (`Song`,
`EffectSlot`, `ChannelMisc`, `NoteEvent`), not just DSP:

- `FlmEffects`' module mapping and slot engines (its pure control laws are in
  `flm_fx`), `FlmNoteFx`, `FlExtraFx` (the clock / tuner UI parts),
  `MaximusFx` (wraps `HarmlessFx`), `HarmlessFx`, `Vfx*`, `VisualFx`,
  `EdisonFx`, `NewtoneFx`, `ToxicFx`, `HardcoreFx`, `DistructorFx`,
  `StereoFx`, `EmphasisFx` (needs `EmphasisEngine`), `FruityBasicFx`.
- `ChannelMiscFx` application sites that depend on engine-side `Song`/channel
  ownership (the rack's note scheduling in `RackRenderer`/`ChannelBurn`); the
  pure tracking/echo/levels laws on the minimal views are ported.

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
