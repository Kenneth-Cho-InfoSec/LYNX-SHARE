# lynx-effect-registry porting notes

Rust port of the effect registry in `src/core/Effects.cpp` (`effectInfo` / `effectInfoOf`).

## Ported

| C++ | Rust | Notes |
|---|---|---|
| `Effects.cpp` `effectInfoOf` (the `EffectInfo` table) | `src/lib.rs` `EFFECTS` | All 156 `EffectKind` entries through `lastEffectKind` (`Diptych`), in enum order. |
| `EffectInfo::name` | `effect_name` / `effect_from_name` | Effect names are unique (checked by a test). |
| `EffectInfo::params` | `param_count`, `param_name`, `param_from_name`, `param_default` | Parameter order is the C++ vector's order. |
| `EffectParamInfo::defaultValue` | `param_default` | Stored as the exact `f32` the C++ produces. |
| `formatEffectParam`-derived range/unit/step/text | `param_range`, `param_min/max/step/unit`, `format_effect_param` | Real-world min/max/step/unit plus the oracle's verbatim texts at v=0/.25/.5/.75/1 (bpm 120); values are 0..1 in the model. The Pocket branches with a Rust helper call `lynx-fx` directly (distortion, limiters, leveller, gate, trance/tape delay, autoduck with bpm, chorus, spacer, stereoizer, wow/flutter, phaser, flanger, tremolo, waveshaper, compressor, spreader, comb, multiband, tape stop, EQ, graphic EQ, filter, multi FX, reverb classic, reverb 2, reverb). |
| `hiddenEffectParamName` / hidden-param layout | `hidden_param_name/index/indices`, `is_hidden_param` | Includes the C++ hidden state parameters (Compressor law values, Prism revision, Ridge Strip `32C voicing`, Spiral Echo state, etc.). |
| slot helpers | `default_state_len`, `make_effect_slot`, `saved_effect_param_count`, `upgrade_loaded_effect_params` | State-len/upgrade rules for loaded slots. |
| MIDI port routing | `effect_has_midi_port`, `effect_midi_in_port`, `set_effect_midi_in_port` | Mirrors the C++ MIDI-port routing for effect slots. |
| `Effects.cpp` `formatEffectParam` base switch | `base_param_text` (private, in `src/lib.rs`) | Exact translation where the laws exist here: EQ, Compressor, Delay, Reverb, Limiter, Filter, Distortion, Chorus, Parametric EQ (LYNX law), Rack Mixer (Live's chain-volume taper), Utility, Volume Gate, Pitch Shift, Freq Shift, Peak Controller, Lo-fi, Pitcher, Squeeze, Vintage Phaser, Auto-pan (shared params, the panner's 9 and the Rhythm voicing), Rhythm Gain, Gross Beat, Crossover, Control Surface, Formula Controller, HTML Notebook. Helper-backed kinds wired from dependencies: Convolver, Equo, Multiband Delay, Emphasizer, Voice Shift, Quell Denoiser, Fruity / Hyper / Vintage Chorus, Flipper phases (`FlPhaseInverter`, `FlCenter`, `FlBassBoost`, `Fl7BandEq`, `FlDelay1`). |
| `Rack.cpp` `rack::volumeGain/volumeValue/panGains`, `RhythmPan.cpp` `rhythmpan::*`, `GrossBeat.cpp` `grossbeat::paramFromRaw/rawFromParam` | `src/helpers.rs` `rack::*`, `rhythmpan::*`, `grossbeat::*` | Live's stored taper points and pan law, the Rhythm voicing's rate/beats laws, and Gross Beat's FL raw ranges (scratch parameter inverted), as used by the texts above. |
| `Effects.h` / `Effects.cpp` pure-logic helpers | `src/helpers.rs` (`filter_second_stage_q`, `set_declared_tails`, `declared_tails`, `biquad_tail_samples`, `saved_effect_param_value`, `fl_pan_matrix`, `SQUEEZE_MAX`, `COMPRESSOR_*`, `autopan::*`, `peq::*` including `response_db_lynx` / `response_db`) | Re-exported from `src/lib.rs`. `peq::response_db` returns `None` for FL-law slots (`peqfl` lives in `lynx-dsp`/`lynx-core-d`); `peq::set_solo_band`/`solo_band` (live `Effect` trait object) remain unported. |
| `Effects.cpp` shared mappings (`dbToGain`, `gainToDb`, `fastTanh`, `sinTurns`, `logRange`, parameter mapping block) | `db_to_gain`, `gain_to_db`, `fast_tanh`, `sin_turns`, `log_range`, `param_map::*` | EQ/Compressor/Renaissance/Delay/Reverb/Limiter/Filter/Distortion/Chorus/Utility laws, delay division names, tail sample rounding. |
| `Effects.cpp` small namespaces | `gate::*`, `pitch::*`, `fshift::*`, `lofi::*`, `xover::*`, `rhythm::*`, `pcorr::*`, `vocoder::*` | Gate attack/release, pitch semitones/cents/window, frequency-shift curve, lo-fi hold/levels, crossover Q designs, rhythmic-envelope curve/`value_at`, Pitcher port/range/note laws (`lib.rs` MIDI routing now uses `pcorr`), Vocoder bands/order/raw (raw uses `lynx-dsp-e`'s `fruity_vocoder::control_min`/`control_max`). |
| `FruityBasicFx.cpp` `flbasic::*ParamText` + laws | `src/helpers.rs` `flbasic::*` | Pan-O-Matic / Balance / Send / Blood Overdrive texts wired into `format_effect_param`, plus the L11 volume law, raw↔0..1 mapping, Pan-O-Matic LFO period, and Send's track/span rescaling (`send_track*`, `save_send_span`). Engines, state parsing and the `Song`-based `saveSendSpanOf` remain unported. |
| `EdisonFx.cpp` `edisonfx::paramText` + laws | `src/helpers.rs` `edison::*` | Edison texts wired into `format_effect_param`, plus record-mode names/hints and mapping, maximum-time choices/frames, and the open-and-record preset. Gate, Processor, Session, WAV files and FL-state parsing remain unported. |
| `Effector.cpp` `effector::formatParam` + laws | `src/helpers.rs` `effector::*` | Effector texts wired into `format_effect_param` (bpm reaches Mod rate), plus algorithm type/name mapping, mod-rate choices/`rate_beats`, and the signed-square modulation amount. The 12 algorithm engines and Kilohearts laws remain unported. |
| `Reeverb2.cpp` `reeverb1/2ParamText` + mappings | `src/helpers.rs` `reeverb::{v1,v2}::*` | Reeverb 2 and Reeverb texts wired into `format_effect_param`, plus FL control ranges/maxima and the `Settings`/`Raw` 0..1↔integer mappings (`from_params` ties-to-even, text raw via `lround`). Plate engines, FL-state parsing and the hidden direct-path law remain unported. |
| `LuxeVerb.cpp` `luxeVerbParamText` + `luxeverb::sp::text` | `src/helpers.rs` `luxeverb::*` (incl. `luxeverb::sp::*`) | All 68 LuxeVerb texts wired into `format_effect_param` (49 controls, 4 sync switches, 15 Space params), plus FL ranges/names/defaults, the bit-exact `engine_value` curve mapping, `Settings` round-trip, and Space decay/rate/predelay/band laws. Engines, FL-state parsing and hidden Space ducking/revision laws remain unported. |
| `FlangusFastDist.cpp` `fastdistfx::paramText` + laws | `src/helpers.rs` `fastdist::*` | Fruity Fast Dist texts wired into `format_effect_param`, plus FL raw ranges, `State`↔params mapping, the L11 `level_law`, and dry/wet/drive `gains`. Waveshaper curve tables/kernels and state parsing remain unported. |
| `FlangusFastDist.cpp` `flangusfx::paramText` + control mapping | `src/helpers.rs` `flangus::*` | Fruity Flangus texts wired into `format_effect_param`, plus FL raw ranges/defaults/names, `State`↔params mapping, and the L11 `control_gain` sign rule. The Flangus engine and FL-state parsing remain unported. |
| `FlangusFastDist.cpp` `flangerfx::paramText` + mapping | `src/helpers.rs` `flanger::*` | Fruity Flanger texts wired into `format_effect_param`, plus FL raw maxima/defaults/names, `State`↔params mapping, and the plugin's `law` curve. The Flanger engine and FL-state parsing remain unported. |
| `FruityDynamics.cpp` `limiterParamText` + names/mapping | `src/helpers.rs` `limiter::*` | Fruity Limiter texts wired into `format_effect_param`, plus FL control min/max/defaults/names, the 18 controls + exact-ceiling `State`↔params mapping, and the base-7/base-3 laws. The Limiter engine remains unported. |
| `FruityDynamics.cpp` `compressorParamText` + names/mapping | `src/helpers.rs` `compressor::*` | Fruity Compressor texts wired into `format_effect_param`, plus FL control min/max/defaults/names, the 6 controls + look-ahead `State`↔params mapping, and the eight release-mode names. The Compressor engine remains unported. |
| `FruityShapers.cpp` `waveShaperParamText` + names/mapping | `src/helpers.rs` `wave_shaper::*` | Fruity WaveShaper texts wired into `format_effect_param`, plus FL control ranges/names, the four knobs + four switches `State`↔params mapping, and the oversampling choices. The curve table and engine remain unported. |
| `FruityShapers.cpp` `softClipperParamText` + names/mapping | `src/helpers.rs` `soft_clipper::*` | Fruity Soft Clipper texts wired into `format_effect_param`, plus FL control ranges/names and `State`↔params mapping. The engine remains unported. |
| `FruityFilters.cpp` `freeFilterParamText` | `src/helpers.rs` `free_filter::*` | Free Filter texts wired into `format_effect_param`: all seven FL types and the frequency curve. The Free Filter engine and state parsing remain unported. |
| `FruityFilters.cpp` `fastLPParamText` + names/mapping | `src/helpers.rs` `fast_lp::*` | Fruity Fast LP texts wired into `format_effect_param`, plus raw ranges/names and `State`↔params mapping. The engine and state parsing remain unported. |
| `HardcoreFx.cpp` `paramText` / `paramName` + slot mapping | `src/helpers.rs` `hardcore::*` | Hardcore texts wired into `format_effect_param`, plus `toSlot`/`fromSlot` (cabinet and pedal types), all 50 parameter names, and the pedal names. The pedals, cabinet and engine remain unported. |
| `FruityDelayBank.cpp` `globalText` | `src/helpers.rs` `delay_bank::*` | Delay Bank's four global control texts wired into `format_effect_param`, plus the L11 volume law and raw↔0..1 mapping. The bank state controls and engine remain unported. |
| `EmphasisFx.cpp` `paramText` + `engineValue`/`rawValue` | `src/helpers.rs` `emphasis::*` | Emphasis texts wired into `format_effect_param`, plus FL's raw ranges/defaults, `State`↔params mapping, the engine values (ceiling included) and mode names. The limiter engine and state parsing remain unported. |
| `Transmitter.cpp` `paramText` + `engineValue`/`rawFromParam` | `src/helpers.rs` `transmitter::*` | Transmitter texts wired into `format_effect_param`, plus FL's 42 control ranges/defaults, raw↔0..1 mapping, engine values, section/mode names and the synced-delay text. The engine and state parsing remain unported. |
| `FruityDelay.cpp` `delay2ParamText` + names/mapping | `src/helpers.rs` `delay2::*` | Fruity Delay 2 texts wired into `format_effect_param`, plus FL's raw ranges/defaults/names, `State`↔params mapping and the `rawOf` rounding/clamping. The engine and state parsing remain unported. |
| `FruityDelay.cpp` `delay3ParamText` + `delay3EngineValue` | `src/helpers.rs` `delay3::*` | Fruity Delay 3 texts wired into `format_effect_param`, plus FL's raw ranges/defaults/names, `State`↔params mapping and the engine-value normalisation (controls 2, 3 and 13 raw). The engine and state parsing remain unported. |
| `StereoFx.cpp` `stereoShaperParamText` + mapping | `src/helpers.rs` `stereo_shaper::*` | Stereo Shaper texts wired into `format_effect_param`, plus matrix/delay/phase `State`↔params mapping, the matrix-gain knob law and the shared delay/phase curves. The engine and state parsing remain unported. |
| `StereoFx.cpp` `stereoEnhancerParamText` + mapping | `src/helpers.rs` `stereo_enhancer::*` | Stereo Enhancer texts wired into `format_effect_param`, plus `State`↔params mapping, the volume knob law and the delay curve. The engine and state parsing remain unported. |
| `StereoFx.cpp` `transientProcessorParamText` + mapping | `src/helpers.rs` `transient_processor::*` | Transient Processor texts wired into `format_effect_param`, plus raw maxima and `State`↔params mapping. The engine and state parsing remain unported. |
| `StereoFx.cpp` `spreaderParamText` + mapping | `src/helpers.rs` `spreader::*` | Spreader texts wired into `format_effect_param`, plus raw ranges, `State`↔params mapping and the low-bypass Hz curve. The engine and state parsing remain unported. |
| `FacetEq.cpp` `paramText` + value laws | `src/helpers.rs` `facet::*` | Facet EQ texts wired into `format_effect_param` for the band fields and every global control, plus the shape, frequency, gain, Q, slope, dynamics, placement, analyser and display laws. The engine and state parsing remain unported. |
| `ApexLimiter.cpp` `paramText` + value laws | `src/helpers.rs` `apex::*` | Apex Limiter texts wired into `format_effect_param`, plus gain/ceiling/look-ahead/release/attack, dither, shaping, meter, oversampling, display and loudness laws and their names. The limiter engine remains unported. |
| `NewtoneFx.cpp` `paramText` / `toParams` | `src/helpers.rs` `newtone::*` | Newtone and Newtime's slave-to-host switch text and slot mapping. The editors, their engines and state parsing remain unported. |
| `FruityFilters.cpp` `filterParamText` + mapping | `src/helpers.rs` `fruity_filter::*` | Fruity Filter texts wired into `format_effect_param`, plus `State`↔params mapping and the cutoff coefficient-to-Hz law. The engine and state parsing remain unported. |
| `FrequencySplitter.cpp` `paramText` + derived laws | `src/helpers.rs` `frequency_splitter::*` | Frequency Splitter texts wired into `format_effect_param`, plus the frequency, slope, level, FFT size and quality-name laws. The engine and state parsing remain unported. |
| `TransporterFl.cpp` `paramText` + `engineValue`/`rawOf` | `src/helpers.rs` `transporter::*` | Transporter texts wired into `format_effect_param`, plus FL's 25 raw ranges, `State`↔params mapping, engine values and note names. The engine and state parsing remain unported. |
| `PitchShifterFl.cpp` `psfl::paramText` | `lynx-dsp-e` `pitch_shifter_fl::param_text` (existing dep, wired in `src/lib.rs`) | FL Pitch Shifter texts wired into `format_effect_param`. The engine lives in `lynx-dsp-e`; not duplicated here. |
| `HardwareInsert.h` `hwinsert::paramText` + value laws | `src/helpers.rs` `hwinsert::*` | Hardware Insert texts wired into `format_effect_param`, plus dB/gain, channel and round-trip value laws, routing/mode checks and the `setup=` measured-setup state. The device engine, ping and `Song` routing scans remain unported. |
| `Scratcher.cpp` `scratcher::paramText` + controls/state + `Dvs.cpp` combo/format tables | `src/helpers.rs` `scratcher::*`, `dvs::*` | Scratcher texts wired into `format_effect_param`, plus FL control ranges/raw↔value laws (Delphi ties-to-even rounding), defaults, `parse`/`toFl` FL state, `prepareSample`, RIAA coefficients, and the DVS combo list, format table and register step. The turntable engine and DVS decoder/`warm` remain unported. |
| `LynxTune.cpp` `lynxtune::paramText` + value laws + `VocalPitch.cpp` scale half | `src/helpers.rs` `lynxtune::*`, `vocal::*` | LYNX Tune texts wired into `format_effect_param` for all 96 params, plus retune/formant/transpose/reference, speed/tolerance, throat/breath laws, `transposeInScaleNote`, the round-152 key map, `noteStatus`/`targetNoteKeys`/`targetNote`, latency, range presets, shared-scale capture/apply/publish, and vocal scale names/masks/`nearestNote`. The detector/shifter engines, breath stage and `sendScaleToAll` remain unported. |
| `FlExtraFx.cpp` `flextra::mute2/bigclock/tuner/htmlnotebook` `paramText` + state + analyzer + HTML reader | `src/helpers.rs` `flextra::*` | Mute 2, Big Clock and Tuner texts wired into `format_effect_param`, plus Mute 2 channel laws/block muting and FL state, Big Clock display laws and pattern-mode/`clock_text_at` digit formatting (song-mode bar lookup left to caller), the Tuner YIN `Analyzer` and FL state, the HTML NoteBook `address`/`stateFor`/`isWebAddress`/`parse` reader (title, blocks, runs, entities, attributes) and `inertPluginNote`. The `Effect` wrappers, Big Clock/Tuner `Effect` process and song-mode `clockText` remain unported. |
| `LovePhilter.cpp` `philter::paramText` | `lynx-dsp` `love_philter::param_text` (new dep, wired in `src/lib.rs`) | Fruity Love Philter texts wired into `format_effect_param`. The engine and state (de)serialisation live in `lynx-dsp`; not duplicated here. |

## Source of truth

A dumper (`/tmp/effect_dump.cpp`, not committed) includes the repository headers, links
`build-cpp/liblynx_core.a`, and prints for every kind its index, name, parameter count, and
each parameter's index, name, default (both `%.9g` and its exact `f32` bits), plus
`hiddenEffectParamName` for every index. `/tmp/gen_registry.py` turns that output into
`src/lib.rs`.

The count is 156, not 164: `EffectKind` currently ends at `Diptych` (index 155). If the enum
grows, re-run the dumper and generator.

## Tests

- `every_kind_has_an_entry`: table size, unique kinds, first/last kind, table order.
- `param_table_checksums`: per kind, FNV-1a 64 over the name and each parameter's name,
  default bits and range bits, against the values computed from the C++ dump.
- `kind_name_round_trip`, `param_name_round_trip`, `hidden_params`.
- `format_effect_param_samples`, `make_effect_slot_and_saved_count`.
- `tests/format_parity.rs` `ported_branches_match_cpp`: off-grid (0.3, 0.7) C++ texts for
  every parameter of the vocoder, Gemini Doubler and the Pocket kinds whose text comes
  from a Rust helper (including Pocket MultiFX and the three Pocket reverbs), plus every
  parameter of Fruity Phaser, Ridge Strip, Glow Leveler and Hush De-esser.
- `tests/format_parity.rs` `cpp_base_and_helper_branches_match` / `cpp_autopan_rate_text`:
  the off-grid texts the C++ suite checks for the base switch and helper-backed kinds
  (Compressor's Renaissance ranges, Peak Controller shapes / degrees, Lo-fi bits, the Delay
  division, the PEQ type name, Fruity/Hyper/Vintage Chorus, Multiband Delay, Emphasizer,
  the FL legacy phases, Auto-pan's rate).
- `helpers.rs` law tests: `rack_taper_and_pan_laws` (`Rack183cTests.inc`), 
  `grossbeat_raw_mapping_round_trip` (`Details190oaTests.inc`, `Parity190pyTests.inc`,
  `FlTails190gkTests.inc`), `rhythmpan_rate_and_beats_laws` (`RhythmPan.cpp`), and the
  Rack Mixer / Rhythm Gain / Auto-pan Rhythm / Gross Beat texts in `CPP_CASES`
  (`Tp172dTests.inc`, `Parity150aTests.inc`, `Parity152Tests.inc`, `ParityTests129.inc`).
- The every-sample check (`format_effect_param_samples`): each stored oracle text at
  v = 0/.25/.5/.75/1 must equal the formatter's output, which pins every exact branch to
  the C++ dump.

Repeated parameter names within one kind (for example EQ's two `Mid`) resolve to the first
occurrence in `param_from_name`; the round-trip test asserts that rule.

## Not ported here

- The effect engines, `processEffectSlot`/DSP, and the `Effect` classes of `Effects.cpp`.
- `formatEffectParam` base branches still on the sampled oracle texts (no law or helper in
  this crate yet): Fruity
  Distructor,
  the Epoch/Atrium/Foil/Nebula/Halo/Horizon verbs,
  Echoform/Spiral Echo/Orbit/Lattice Mod, Crest/Prism/Sentry, FL Frequency
  Shifter, FL Low Lifter,
  WaveCandy, Visualizer, XY/XYZ Controller,
  the `mixsuite::paramText` kinds other than Ridge/Glow/Hush (Aether, Ember,
  Kiln, Fret, Shell, Strike Shaper, Anvil Bus, Corrode, Soundboard, Platter, Timeprism,
  Harmonia, Diptych).
- `formatEffectParam` with a parameter context, remaining branches:
  - (none for Pocket, Fruity Phaser, Ridge/Glow/Hush: all dispatch to Rust helpers in
    `lynx-fx`; the other `mixsuite::paramText` kinds above have no `StripKind` helper yet.)
  - PEQ is covered by `peq::order_text` / `peq::width_text`.
- `peq::setSoloBand` / `soloBand`: need the live `Effect` object (not in this crate); skipped.

The crate is a workspace member (`rust/Cargo.toml`): `cargo test -p lynx-effect-registry`.
