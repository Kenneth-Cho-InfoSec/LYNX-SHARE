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
- Remaining (in `harmor_patch`, see below): the voice `Record`/`Engine` render and
  resynthesis itself (the rack derivation in the patch is done): `analyseResynthesis` needs FL's resampler
  (`FlResampler`, quality-6 windowed sinc — ported in `lynx-engine-d`, not a dependency of
  this crate) and the loader's Ogg/WavPack branches. `harmorUsesResynthesis` is ported
  (uses `parse_image`).

### `harmor_patch` (Harmor.cpp derived Part/Patch, pure laws)

- `harmor_patch.rs`: the closed-form tables (`Table` with zero-cut/trim/finish,
  `shape_table` for every known filter/resonance code incl. the custom-curve codes
  17/18/110/111, `mask_table`, `global_eq`, `phaser_info`/`phaser_table`), the derived
  `Part` (`build`: articulator smoothing, harmonic ratio law, timbre tables with the
  blend modes and local EQ, phase table, global-EQ frequencies, part pitch/delay/fade/
  glide laws, blur coefficients and mask, protection/clip tables, unison table and
  detune law, portamento/tremolo/vibrato laws, harmonic-randomness trim, the module
  chain with `firstF`/`b69`, phaser (incl. custom curves 209/210), prism table, pluck
  tables, harmonizer distance/mask, and the stored-image build — a resynthesis-mode
  image reports the sample-not-found fallback and plays its timbres, no `FlResampler`
  here), and `Patch` (block size, both-part gains and active parts, declick, note
  laws, `apply_fl_param`, and the prepared effects rack: `build_patch_with_comp`
  builds `HarmorRackSettings` from the state (order, distortion = GI(48),
  precision, fs/bpm, the compressor preset via `make_maximus_preset` on
  `with_maximus_params` with globals 49–52 → parameters 5/8/21/34), prepares the
  rack and keeps it on the patch (`Option<Arc<Mutex<HarmorRack>>>`, the C++ shared
  `FxHook`) only when a unit is on; `build_patch` passes an empty compressor
  state, as the C++ default), plus `harmor_fallbacks` for a plain saved state
  (`"state not usable"` when unreadable).
- Tests (7): shape/phaser/mask/global-EQ table laws; a hand-built default part (ratio,
  timbre/local-EQ values, pluck/protection/clip tables, filter edges, chain defaults,
  declick); the fallback strings for unknown filter/resonance/clip/blend/phaser codes
  and an unavailable compressor preset; the module chain order with both parts enabled
  and the two-part gain law; the timbre blend modes; `apply_fl_param` for Mod X/Z and
  both filter knobs; the rack derivation (absent when all units are off, kept for
  distortion/chorus/delay, compressor fallback with an unusable comp state).

### `kepler` (Kepler.{h,cpp}, pure-logic surface)

- `kepler.rs`: the "Kepler-1" (versions 2…4) and "Kepler-2" state readers (`parse_state` /
  `parse_exo_state`: panel→internal map, trailing velocity/sub-phase floats, the version<4
  LFO1 BPM-sync rate rewrite, matrix slots, the refused ×4-oversampling / alt-oscillator /
  gate-noise bytes), FL 2026's 16-byte Exo wrapper (`exo_wrapper_size`, sizes re-based on
  parse), `kepler_state_usable` / `kepler_exo_state` / `kepler_exo_in_fl_wrapper` /
  `kepler_panel_offset`, both engines' parameter defaults (`default_param` /
  `exo_default_param`), the 11-point law tables with the engine's `table` interpolation,
  the automatable lists (`kepler_params` 36 panel positions, `kepler_exo_params` 153 internal
  indices — pitch-bend range and the hidden Juno-index option excluded, as in the C++), and
  the value read/write laws (`kepler_value` / `kepler_set_value`, including growing a
  34-float Kepler-1 state to 36 and an Exo state below 0x9b floats, wrapper size included).
- Not ported: the engine render and `keplerDllUsable` / `keplerExoDllUsable` — they need the
  LFO shape (2 170 points) and noise (683 269 points) tables read at run time from the user's
  analysed `engine_x64.dll`; without the DLL the C++ keeps its synth approximation.
- Tests: the C++ state cases (`tests.cpp` `kepler_engine` state part: 178-byte default state,
  offsets, broken magic, version-3 refusal; `KeplerExo167dTests.inc`
  `kepler_exo_state_layout`: wrapped state, NaN / truncated / ×4 refusal, bad wrapper size),
  parsed panel/trailing values and order, the old-state LFO rewrite (and its absence at
  version 4), defaults and panel map, value defaults for absent panels, both state-growth
  edits (incl. the wrapped outer size), and the parameter-table shapes/names.

### `slayer` (Slayer.{h,cpp}, pure-logic surface)

- `slayer.rs`: the saved-state reader (`parse_state` / `slayer_state_usable` /
  `slayer_state_params`: int version, 28 parameter integers at version 0, 29 at version 1,
  parameter 28 reading 0 for a version-0 state), the front-end control maxima
  (`PARAM_MAX` / `slayer_param_max`, 1 out of range), and the host-level laws
  (REA_rodada79 §2): `midi_velocity` (Init.Vol → MIDI velocity, float32 inner ratio,
  ties-to-even rounding), `key_from_pitch`, `pitch_bend` (ProcessEvent 4), `midi_pan`
  (ProcessEvent 2), FL's ComputeLRVol pan law (`pan_law`, the x87 argument reduction
  evaluated in f64) and `host_gains` (twice the channel gain through it).
- Not ported: the engine render and `slayerDllUsable` — they need the recorded pick
  excitations and chord/glide tables read at run time from the user's analysed
  `Slayer_Engine.dll`, and the engine itself runs in x87 64-bit truncating arithmetic.
- Tests: the C++ cases (`tests.cpp` `slayer_state`: version 0/1 states, truncation and
  version-2 refusal, maxima, the velocity points; `slayer_host_levels_and_automation`:
  pitch-bend / MIDI-pan / host-gain values; `slayer_engine`: velocity 102 at 0.8 and the
  atan2-derived MIDI pan −26), plus `keyFromPitch` clamping.

### `ogun` (Ogun.{h,cpp} + Inflate.{h,cpp}, pure-logic surface)

- `ogun.rs`: the DEFLATE/zlib reader and stored-block writer (`inflate_zlib` /
  `zlib_stored`, Adler unchecked as in the C++), the state reader (`parse_state` /
  `ogun_state_usable` / `autogun_state_usable`: version-word gate incl. the 0x130004 cap
  and the round-190su refused-preset FNV gate, the version < 14 shorter P block rewritten
  to today's image, both comment forms, Autogun's version ≥ 19 seed, the 13 articulators
  with unstaged ones reset to `default_articulator`, the 4 per-partial maps with the
  pre-version-5 Forced default, and the version < 6 log-axis resampling — the point-curve
  evaluator (`Evaluator`: build with the decay/loop/sus point shift, the segment shape
  laws, the sustain-level weights, `valueAt`/`render`/`seqEval`/`isConstant`),
  `ogun_links_velocity`, the raw accessors (`ogun_param` / `ogun_set_param`:
  indices 64/65 the delay switches after P, 53 the reverb's low byte, the state re-wrapped
  with its version word kept), `ogun_current_layout` (version < 14 rewritten in
  version 14's layout, curves as version-3 records), and the derived Patch
  (`build_patch`: the quality table, master/timbre/filter-knob laws incl. `mix32`
  seeds, the 13 prepared articulators with their 513-point X/Y tables, the per-partial
  maps with pattern/isqrt laws, the update span and `gnorm`, seed-3 phases via
  `rand32f`, the EQ bands (`design_coef`), and the chorus / delay / reverb
  coefficient derivations onto `plate_reverb::PlateReverb`) plus `ogun_fallbacks`
  (the patch list at 44.1 kHz plus the Seed-2-random entry).
- Not ported: `renderReference` (the inverse-FFT timbre engine and its voices; the
  `Fft::init` tables serve only it, so the patch carries just `fft_n`) and the
  Autogun Magic Dust stage.
- Tests: stored + dynamic-Huffman inflate vectors and refusals; the version-18 state
  cases from `tests.cpp ogun_engine` (params 17/52, delay indices, truncation and
  version-13 refusals, link-velocity byte) and the set-param round trips; the
  `Sytrus288_190suTests.inc` old-version sweep (versions 0…9 usable, upgraded header and
  P-block/loader bytes, log-axis flag, idempotent current layout, cut-state passthrough,
  Autogun refusing v9, flat-vs-ramp Decay map resampling, loader-default articulators);
  the version-word gate; curve-reader NaN and version-0 record rules; and the Patch
  laws (quality/qt bump, master incl. the Autogun quarter level, seed literals, each
  fallback string, map transform/trim/pattern/isqrt/norm, X/Y tables, chorus tap
  gains, delay offsets and wet law, reverb lines/wet/predelay sentinels).

### `sytrus` (SytrusEngine.{h,cpp}, pure-logic surface) + `sytrus_engine`

- `sytrus.rs`: `parseState` for every layout FL's presets use (versions 5–25,
  old states moved to today's model as the plugin's loader leaves them),
  `writeState` in today's version-25 layout, `upgradeState`, the "Main settings"
  page (`settings` / `setting_value` / `set_setting` with the modulation matrix),
  the RTF info-text conversion, the matrix cell and level-curve laws (`cell`,
  `g_curve`), and `automatable`.
- `sytrus_engine.rs`: the pure engine laws, no render: the articulator curve
  evaluator (`Curve`: build, prepare's modulation weights and end point, `level`,
  the modes 0–9 curve shapes, `map_value`, `is_default`, `count`), the LFO
  oscillator (`LfoWave`: tension/skew/pulse-width build, 32-bit phase `value`,
  unipolar), the operator shape (`shape_params`, `base_shape`, `TensionCurve`),
  and the filter units' parameter conversion (`FiltDef::build` incl. the type-0
  sine table, `g11`, `alt_exp`, `biquad_coefs`, `filter_coefs` for types 0–12),
  plus the articulator defaults (`build_arts`: constructor masks, offsets,
  clamp, map-default flags, LFO start phase, active list) and the operator
  wavetable (`op_wave`: harmonics with phase / half / even / absolute flags,
  skew and sine shaping, peak normalisation, tension, the radix-2 real FFT and
  its inverse, pre-filter band-limiting with the optional Gibbs window), and
  the post-chain units' pure laws (`Decim2` half-band decimator, `Ramp` slope
  limit, `Delay` build / write / process with its ring, offsets, gain and
  feedback ramp), and the filter kernels (`FiltState`, `lane_ramp`, `ramp_out`,
  `filter_run`: state-variable stages with plain or ramped gains, biquad,
  Mango ladder linear/saturated, Cherry phaser), the filter sub-block
  (`filter_seg`: cutoff/resonance/gain offsets, coefficient cache, oversampled
  kernels, ramped Lime LP/HP and SVF kernels, gain lanes), and the chorus
  (`Chorus`: tap table, build from the knobs, interpolated ring read,
  LFO advance, zero-input path), the 3-band EQ (`EqBand`: biquad build for the
  three band kinds, float32 process, activity countdown), the plate reverb
  (`Reverb`: delay lengths from the room, damping / pre-delay / decay / colour
  coefficients, the full tank process, the 2-second silence bypass and clear)
  and the output `DcBlock`, and the articulator state machines (`EnvSt`: the
  point/stage walk with knobs, modulation and release; `LfoSt`: the envelope
  driving the 32-bit wave phase; `ArtSt`: base + map tabs then envelope and LFO
  combined by the articulator mode), and the per-voice unison parameters
  (`Uni`, `K_UNI_DET`, `K_UNI_ENV`, `unison_params`: order clamp, detune law
  through the 11 / 41 curve, pan / volume / phase / envelope variation, the
  alternate type's table row, the sub layer), and the operator voice state
  (`OpV`) with its four-lane block reader (`block_op`: volume ramp, lane phases,
  truncated table index and interpolation), and the per-sample operator render
  (`per_sample`: table lookup with the FM input, noise LCG, ring modulation into
  the target operators, modulation growth, volume ramp, FM accumulation;
  `pluck_sample_d`: the plucked string's delay and interpolation), the filter
  voice state (`FiltV`), the voice's articulator accessors (`voice_out`,
  `voice_art_active`), its ramped output `mix`, the release `end_check`, the
  filter waveshaper (`waveshape`, nearest / interpolated, bipolar / unipolar)
  the filter input laws (`sum_filter_inputs`, `apply_filter_volume`), the
  sub-block scheduler (`VoiceScheduler`: tick boundary, first tick, grid tick)
  the unison accumulation (`accumulate_unison`, `merge_unison_master`), and the
  per-tick gain laws over a voice view (`VoiceGainView`): `ramp_inc`,
  `pan_gains` (pan position, cached cos/sin, L/R and FX gains, written through
  the `PanUnit` trait that `OpV` and `FiltV` implement via `PanState`) and
  `pluck_coef` (loop filter, delay increment), and the tick glue
  (`tick_gains`: active articulators, release-state move, filter and operator
  articulation blocks, modulation / FM / volume increments, pitch factor), and
  the voice pool's allocation decisions (`VoicePool`: `free_voice`,
  `free_voice_obj`, `count_free`, `steal_oldest`, the polyphony limit's oldest
  group, age tick) with `init_vol` (FL velocity → Init.Vol), and the note
  start's routing (`NoteEvent`, `NoteRouting`, `route_note`: OSC grouping,
  pitch, portamento; `mono_key_kills`; `unison_layout`: master/slave weights),
  the main-page override read (`mval`), the note-start scalars
  (`voice_scalars`: pitch, master gain, rate-dependent base / ramp / pan, FX pan,
  GLOBAL pitch flag), the operator DC-guard ramp (`declick_params`), the
  operator matrix and flags (`setup_op_matrix`: output / FX gain, pan cell,
  activity, FM and ring lists; `setup_op_flags`: volume, pitch range, noise,
  ratio / offset, start phase, band limit, pluck, DC, GLOBAL phase) and the
  filter units' setup (`setup_filters`: inputs, chained input, gains, pan,
  note-on volume, reset), the noise-sequence jump (`lcg_jump`) and the block's
  assembly laws (`assign_noise_sequences`: reverse voice order, skipped finished
  voices; `idle_fast_path`: empty active list and over 2 s of silence).
- Also ported there: the patch assembly (`Patch` / `parse_patch`: prepared arts
  via `build_arts`, the three filter waveshaper tables (`build_shaper`, uni/bipolar
  rasterisation through `Curve::map_value` with int16 clamping), and the operator
  wavetables (`op_wave`) with their `rfft` spectra for band-limited non-plucked
  operators, built only when the operator can sound or is plucked (cell routing
  or op byte 0x826); `Cd` and `rfft` are now public). Test:
  `parse_patch_builds_tables_spectra_and_shapers`.
- Not ported: the rest of `Engine::Impl` (voice batch rendering, effect routing,
  the post chain's assembly) and the `Voice` filter-block calls; the state
  reader is `sytrus.rs`.
- Tests: the version-5–16 state upgrade sweep from `Sytrus288_190suTests.inc`
  and `tests.cpp sytrus_main_settings` (in `sytrus.rs`); curve points, weights,
  shapes, map and level values, LFO fields and phases, shape/base-shape and
  tension points, filter definitions and coefficients, the articulator
  masks/defaults, the post-chain decimator / ramp / delay, the filter kernels and
  `filterSeg` sub-blocks (biquad, ramped SVF, oversampled, Mango, Lime LP/HP,
  passthrough), the chorus taps / ring run, the EQ bands and their carried
  states, the reverb's derived fields / delay lines / rendered block / long-tail
  and cleared-bypass behaviour, the DC blocker, the envelope / LFO / articulator
  state walks, the unison parameter lanes (orders 1 / 3 / 5 with sub, all five
  alternate types, order clamping) and the operator block reader (ramped and
  flat volume, zero volume, negative increment with an odd block), and the
  per-sample operator block (ring target, FM source, noise, pluck), and the
  voice output mix / end check, the waveshaper in both kernels and modes, the
  filter input sum / volume ramp, the sub-block schedule, the unison
  accumulation, the ramp / pan / pluck-coefficient laws, and the tick glue over
  two operators and a filter, and the voice pool (free slot, limit group choice
  with ties, stealing, age cap, velocity law), and the note routing / MONO KEY /
  unison layout, the note scalars / declick ramp, and the operator matrix / flags
  and filter setup, and the noise sequence / idle laws, against values computed by
  the C++ code itself.

### `harmless_bank` (HarmlessBank.cpp, preset data)

- `harmless_bank.rs`: the 21 LYNX-designed Harmless presets in the C++ factory's order
  (`HARMLESS_BANK` / `harmless_bank`): name, category, tags and the `(parameter index,
  value)` list each one sets, including the 12-level mask helper entries; the parameter
  index constants of the C++ enum; `apply_preset` (FL's untouched patch from
  `crate::harmless` with the preset's values, out-of-range indices ignored as in the
  C++ lambda), `relative_of` (`LYNX/<category>/<name>`, no slash for an empty
  category), `path_of` / `index_of_path` (`lynxbank:<n>`, −1 for other paths) and
  the pure `LynxBanks` decisions over a caller view (`PresetChannel`):
  `with_preset` (bad index → nothing; else the preset's sound, the channel's
  instrument kept, the preset's name) and `default_channel` (first preset, named
  after the engine, nothing for an empty bank); the bank registry as a caller
  view (`BankRegistry`: `register` = the C++ Registrar, cached `bank_of`,
  `has_bank`, `kinds_with_banks` in kind order) and a thread-local instance with
  the C++ global functions' names (`register_bank`, `bank_of`, `has_bank`,
  `kinds_with_banks`), plus `harmless_factory`.
- Not ported: the non-bank `ChannelDef` fields.
- Tests: the factory count, order, names, categories and tags; the exact values of
  several presets (including the combo indices, negative values and both mask lists);
  every index inside the parameter vector; `apply_preset` starting from the untouched
  patch and ignoring out-of-range indices; path round trips and refusals, `withPreset`
  keep/rename/refuse and `defaultChannel`; the registry's empty state, build-once
  cache, re-register/remove, kind ordering, empty-bank filtering and the thread-local
  instance.

### `harmless_params` (ModelParamsSynths.cpp `harmlessEngineParams`, EngineParams.h)

- `harmless_params.rs`: the 107 Harmless controls in index order (the 100 knobs,
  then the 7 combos: filter / resonance / phaser / compressor type, timbre color,
  threaded, high quality) with their names, raw ranges and stepped flag, and the
  pure `EngineParam` conversions: `normalised` (raw → 0…1), `raw` (0…1 → raw,
  rounded when stepped), `has_units` / `unit_of` / `raw_of_unit` / `unit_string`
  (no Harmless control has units), plus `find_engine_param` (binary search),
  `harmless_param` and `harmless_param_by_name`; the `Table` get/set hooks over
  the channel's model-parameter list passed in (`harmless_get` / `harmless_set`:
  an empty list reads the untouched patch and a write fills it first, a short
  list is refused, a non-finite stored value reads as the parameter's low bound,
  writes round) and the table-level `raw_value` / `set_raw_value` / `value01` /
  `set_value01` (non-finite values refused, raw clamped through normalised/raw);
  `ModelTable` + `HARMLESS_MODEL_TABLE` and the dispatch over a caller registry
  (`ModelParamTables` with a `ModelChannel` view: `table_of`, `find`,
  `find_by_name`, and the four value functions, a table without hooks reading
  and writing nothing).
- Not ported: the `ChannelDef` itself (callers pass its `instrument` and
  `modelParams`).
- Tests: the count, index order, uniqueness, spot entries and the 107/106
  boundaries; `find` by index / name; the C++ `normalised` values at the test raw
  values for every entry; `raw` for the stepped 26 / 65 / 102 ranges; the
  no-units degenerate `raw_of_unit` (a C++ division by zero giving +inf → 1); the
  get/set hook cases from a C++ harness (empty / short / NaN / out-of-range
  lists, rounding half away from zero, and the wrapper clamps and refusals); the
  dispatch across two engines, a hookless table and an unknown engine.

### `harmless_times` (Harmless.cpp `Patch::build`, time conversions)

- `harmless_times.rs`: `x_of` (float32 (p · float32 (0.001))) and the parameter
  times in seconds at a given sample rate: volume-envelope attack, decay (hold
  at 1000 → −1), release, filter-envelope attack / decay coefficients (0 at
  1000), LFO attack, pluck time (off at 1000 → −1), delay beats (p95/192).
- Not ported: the rest of `Patch::build`.
- Tests: the C++ values at 44.1 kHz for knobs 0, 1, 250, 500, 750, 999, 1000,
  1500, at 48 kHz for 500, and the delay beats.

## Not ported yet

- The engines' front-end glue for the C++ `Instrument` interface itself (this crate has no rack / `ChannelDef`;
  `harmless_front` takes the `ChannelDef` fields it reads as arguments). The LYNX bank presets, the pure
  `LynxBanks` decisions and its registry are ported (`harmless_bank`); the front end stays out.
- Morphine's noise sample is loaded from a file path (`render_reference`'s `noise_path`); the LYNX own-noise
  mapping (`nativedata`) belongs with the front-end.
- Toxic's built-in wave spectra 2…32 live inside FL's `Toxic Biohazard_x64.dll`; only the sine and the
  state's drawn spectra are available here, so states that select the others render empty (as the C++ does
  when the DLL is absent). **Update:** the DLL-bytes half is now ported in `toxic/mod.rs` — `sha256_hex`
  (`core/Sha256.h`), `locate_block`/`DataBlock` (`core/DataLocator.h`), `WAVES_AT`/`WAVES_BLOCK` and
  `builtin_spectra_from_dll` (whole-file SHA-256 for the exact build, located-block relocation for other
  builds, chunk extraction through `toxic/wave_chunks.rs` generated from `core/ToxicWaves.inc`), and
  `builtin_spectra(saved)` reads the file at `saved`. Still not ported: the `nativedata` path policy
  (`isOwn`/`locate`/`isFlFile`) and LYNX's own spectra fallback (`ownSpectra`/`toxicHarmonic`), which
  belong with the front-end; with no readable recognised DLL, `builtin_spectra` returns the sine only.

## Remaining engines

Harmor (+ HarmorResynth), SytrusEngine's render, Kepler's engine render (needs the analysed DLL's
tables; its pure-logic surface is done, see `kepler`), Slayer's engine render (needs the
analysed DLL's tables; its pure-logic surface is done, see `slayer`), Ogun's engine render
(its state reader, derived Patch and fallbacks are done, see `ogun`). Each is thousands of C++
lines; they are ported one per batch. Harmor (7 100 lines) also needs the 3 000-line shared FX rack and,
through `HarmorResynth`, the x87-extended `FlResampler`, so it needs a dedicated multi-file batch.
Its pure-logic surface, modulation core, image core and derived Part/Patch are done
(`harmor`, `harmor_engine`, `harmor_image`, `harmor_resynth` loader, `harmor_patch`);
the Engine render, the patch's effects rack and the resynthesis analysis remain.

