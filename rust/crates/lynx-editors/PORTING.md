# lynx-editors porting notes

## pianorolltools.rs (src/core/PianoRollTools.{h,cpp})

Ported (`cargo test -p lynx-editors`; see report for current workspace build status):

- the score types (`ScoreNote`, `Score`, `Score::length`) and `gridScore`;
- the score file writer and conversion: `writeScore` (FLhd format 0x10, one channel, LYNX PPQ, the version
  text, 24-byte 0xE0 note records with FL's field layout) and `notesFromScore` (with FL's clamps);
- FLP/event-score I/O implemented locally (no `lynx-formats` dep): `parseScore` (reads the .fsc/.flp event
  stream, rescales to LYNX PPQ, handles old 20-byte records / pre-5.3.0 colours) plus `writeEventScore` and
  `parseEventScore` (format-0x18 event scores, one 0xDF record per event, round-tripped at LYNX PPQ);
- the quantizer: `LevelStrengths`, `QuantizeOptions` / `DurationMode`, `nearestGroove`, `moveToward`,
  `blendLevels` and `quantize` (template search window, start / duration / end modes, level blending, dropping
  notes whose velocity reaches 0);
- the flamer: `FlamOptions`, `FlamPreset`, `flamPreset`, `flamOffset` (relative and absolute time), `flam`;
- the LFO: `LfoOptions`, `lfoPeriod`, `lfoCurve` (sine / triangle / square, log speed, start→end interpolation),
  `Level` / `setLevel` and `lfo` applying a curve to a note level;
- `barTicks`;
- the chopper: `ChopOptions`, `chopTimeMultiplier`, `chop` (time multiplier, absolute offset, group notes,
  level blending, colour-12 period and colour-4 last-to-the-end markers);
- the claw machine: `ClawOptions`, `clawTrashNames`, `claw` (period, trashed slice, stretch, time-distortion warp,
  short-note removal);
- the articulator: `ArticulateOptions` / presets, `articulate` (room to the next note or bar, gap, variation with
  an exact `mt19937`, chord chopping, last-chord lengths);
- the chord core: `Chord`, `parseProgression` (with the chord-symbol parser, Roman numerals, accidentals,
  qualities, extensions and slash basses), `chordName`, `detectChord` (FL's exact interval templates, root or
  slash naming, flat/sharp spelling) and `toNumerals`;
- the rest of the chord suite: `ProgressionPreset` / `parseProgressionPresets` / `builtInProgressions`,
  `generateProgression` (the weighted degree table, adventure, exact `mt19937` + libstdc++'s uniform draw),
  `RhythmPreset` / `parseRhythmPresets`, and `ChordWriteOptions` / `writeProgression` (voice leading, rhythm
  cells, bass note, new-note indices after sorting);
- the riff machine: `RiffOptions`, built-in progression/chord patterns (`builtInRiffProgression/Chord` +
  counts), and `riffMachine` (the FL step chain: prog/chord chop, arp, mirror, levels, articulate, groove
  quantize, fit/limit; on existing notes or generating `bars`);
- the NoteTools key-row view (src/core/NoteTools.{h,cpp}, the same local-view section as the select/arp/limit
  helpers below): `KeyRows` (`shown`/`step`), `key_rows` (Fold to scale), `key_rows_of`, `step_on_scale`,
  `move_keys_on_scale`, and the now-public `chords_of`; plus the script-like tools `strum`, `euclidean_hit` /
  `euclidean`, `humanize` and `repeat_notes` (with their options structs); the level scaling law
  (`level_value`/`level_default`/`level_is_bipolar`, `scale_levels`, `fl_level_scale`,
  `scale_levels_with_tension` — the C++ second overload); FL's reference scales
  (`fl_reference_scales`, `scale_for_fl_reference`, `fl_menu_scale_index`); and the note group tools
  (`group_notes`/`ungroup_notes`/`group_of`/`regroup`, `group_chance`/`ungroup_chance`/
  `spread_group_chance`, `limit_restriction_index`); and the Channel Rack graph lanes (`Level::NotePitch`/`Shift`/`Repeat`,
  `level_name`, `step_level`/`step_level_name`, `graph_lane_name`, `graph_value`/`set_graph_value`,
  `graph_default`/`graph_is_bipolar`, `level_text`, plus the note-repeat rates
  `repeat_rate_name`/`repeat_interval`).

`Level` / `setLevel` are this crate's documented view of `notetools::Level` / `setLevelValue`: velocity and
release are 0..1, pan −1..1, pitch ±120 cents around 0.5, Mod X / Y 0..1. lynx-core has no NoteTools port.

Not ported yet (absent, as the rules ask):

- nothing else called out by the original pianorolltools porting notes; new C++ tool additions need a fresh diff.

## gms.rs (src/core/Gms.{h,cpp})

Ported (1:1 round-39 reference model, no `todo!()`/stubs):

- state/patch: `PARAM_COUNT`, `Patch`, `parse_state` ("SSLF" + Syn4/Syn3 preset, wave-name slots), `gms_state_usable`,
  `gms_wave_names`, `gms_param_offset`, `gms_data_usable`;
- wavetable/synthesis core: `gms_wave` (512 band-limited tables from `NativeWavesGms.cpp` recipes), oscillator/envelope/
  ladder/filter/delay/phaser/reverb/FX path, host-slide/live-pitch helpers, `Plugin`/`Held`/`GmsInstrument` and
  `make_gms_instrument` (FLM detected; its module is `gms_mobile`);
- reference render: `RefNote` + `render_reference` for golden-sample checks.

Documented local views (no other-crate edits): FL-install locating reduces to the path itself; rack thread-local
glide/shift/step globals default (no glide, no shift, unstepped).

## gms_mobile.rs (src/core/GmsMobile.{h,cpp})

Ported: the pure-logic surface of FL Studio Mobile's GMSynth:

- the parameters (FLM's own numbering), `PARAM_COUNT` / `WAVE_COUNT` / `VOICE_COUNT` / `CHUNK_SIZE` and the 29 wave names;
- `Patch` + `default_patch` (FLM's default table) and `wave_file_name`;
- the channel state `write_state` / `read_state` ("FLMG" + version 1 + the 75 parameters + the 20-byte CSTM chunk,
  validating the wave indices and the finite values);
- the effect kinds: `fx` constants, `implemented`, `name` and `fx_kind_of`;
- the shared laws: `attack_rate`, `decay_rate`, `amp_release_rate`, `eg_release_rate`, `filter_file_index`, `table_for`;
- the `Player` engine: `Player` (`prepare`/`set_patch` reading `<wave>.spectra` and `FilterTable_Ctf_Res.data` via
  `build_tables`/`build_filter_table`, `note`/`set_param`/`set_pitch_offset`/`set_mod_wheel`/`all_notes_off`,
  `render` in 32-sample chunks, `idle`/`active_voices`), the ten effect slots of `Fx` (DIST, FLNG through the
  local `PocketTape` tape, PHAS, F LP, F HP, DLY, RVRB through the local `Reeverb2` plate engine in the private
  `reverb2` module, PAN, RING, VOX) and `RefNote` + `render_reference`. Boundaries: the C++ caches wave/filter
  tables process-wide; here `set_patch` loads them into the player (same samples). The reverb's gain matrix
  sine/cosine use f64 where the C++ uses x87 extended precision (at most a float ulp apart). `gms_is_flm` stays
  in `gms.rs`.

## slicexdecksnap.rs (src/core/SlicexDeckSnap.h)

Ported: the deck Snap menu modes (`DeckSnap` grid/regions/samples/zero-crossing/pitch-period, count 5),
`DeckWave` (mono sum of the channels), `crossesAt`/`nearestCrossing`, the autocorrelation
`localPitchPeriod` (40 Hz…1 kHz over ~23 ms, every 2nd frame, 0 = no clear pitch) and `snapDeckFrame`
(regions within 12 px, samples rounded, zero-crossing radius `max(8, 6·px)`, pitch-period rising-crossing
search with the zero-crossing fallback). Tests are `Livefix190jdATests.inc`'s `livefix190jd_slicex_deck_snap_modes`
(441 Hz sine, period 100 frames) plus crossing/edge, stereo-sum and fallback edges. The C++ raw pointers
become slices; a slice shorter than `frames` reads 0 past its end instead of reading out of bounds.

## simplesteps.rs (src/core/SimpleSteps.{h,cpp})

Ported: `kitRows` (a Drums track's kit channels in channel order), `rowKey`/`rowForKey` (BandLab's
A O F I E J K L), `letterPattern` (A by the track's name, else its first pattern clip; B…H by
"<track> B"…), `lettersWithPattern`/`letterOf`, `ensureLetter` (made once, empty, as long as A, the
track's colour), `addLetterClip` (BandLab's overwrite: left part kept, right part goes on with its
content, covered clips go), `stepCount`/`lengthBars`/`setLengthBars`, `shade`, and `playingStep`
(song-mode clip position, pattern-mode position). Tests are `Details190lrTests.inc`'s
`details190lr_drum_machine_rows_letters_and_clips`.

`core/SimpleTracks` has no `lynx-core` port yet, so the two readers this module needs — `kindOf`
restricted to "is a Drums track?" (audio mode, a valid insert with instruments, no `simplePad` channels)
and `insertOf` — are ported locally from `SimpleTracks.cpp`, as the other local views above. The C++
test's drum song is built by hand to the same shape its `addTrack` produces.

## polyedit.rs (src/core/PolyEdit.{h,cpp})

Ported (the pure-logic surface; tests `PolyEdit190lkTests.inc` / `PolyEdit190loTests.inc`):

- the saved model: `Edit` (with `pitchMoves`/`identity`), `Note` (`f0At`, `medianMidi`), `Model`
  (`edited`, `frameSeconds`), `Detector`/`AnalyseOptions`;
- the pitch split: `pitchParts` (centre, drift = 2×180 ms smoothing, modulation = 2×35 ms minus drift)
  and `pitchCurveOf` (drift/modulation scales plus a drawn curve);
- the engine note order: `analysisIndex` (active notes first, candidates after) and `activeNotes`;
- the "LXPE" form: `write` (version 2, little-endian, identity edits dropped) and `parse` (versions 1
  and 2, broken blobs rejected), `stateKey` (FNV-1a) and `sameNotes`;
- the render cache and prepared-analysis store policies as generic local views (`RenderCache`:
  6 entries, 2 states per key, ~400 MB, newest always kept, lookup promotes; `PreparedStore`:
  4 entries / ~256 MB, `take` removes either way and returns the value only on full `notes`
  equality) — the C++ `renderedFor`/`remember`/`clearCache` and `keepPrepared`/`takePrepared`/
  `preparedCount`/`clearPrepared` over `SampleData` / `polyphonic::Analysis` payloads.

Absent (not stubbed): everything needing PitchNet's engine and `SampleData`, neither of which has a
port this crate may use — `analyse`, `toAnalysis`, `render`, `renderNote`, `prepareMasks`.

## Testing

Pianoroll tests cover edge cases, round-tripped score/event-score (including the real FL 2026.1.7 event-score fixture
from `Issues178aTests.inc`), riff-machine checks, and C++-derived parity tests from `tests.cpp` (`prtools_*`),
`Round190vqTests.inc` (`round190vq_chopper_group_notes`), and `Rea153Tests.inc` (`rea153_chord_detection_matrix`):
46/46 `pianorolltools` tests pass. GMS tests cover state parsing/offsets and a reference render against golden samples
of the round-39 model: 3/3 pass (the render is exact; the earlier 2e-5 difference at index 5000 was the cutoff table's
float rounding, `(float)pow(2, e) * 0.0005f`, not `(pow(2, e) * 0.0005)` in double). `gms_mobile` tests are derived from
`tests/FlmGmsynth190abTests.inc` (defaults and kinds, wave names, state checks, the laws with their exact float bits,
and the engine test run against synthetic `.spectra`/filter-table files: default-patch level/fundamental/pan,
voice stealing, transpose/Osc B, the filter law, silence without data files, and every effect kind on/off).
Run: `cargo test -p lynx-editors`.
