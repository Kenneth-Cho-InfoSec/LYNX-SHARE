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
  quantize, fit/limit; on existing notes or generating `bars`).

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
  `make_gms_instrument` (FLM detected but FLM module not reimplemented here; such a channel stays silent);
- reference render: `RefNote` + `render_reference` for golden-sample checks.

Documented local views (no other-crate edits): FL-install locating reduces to the path itself; rack thread-local
glide/shift/step globals default (no glide, no shift, unstepped).

## Testing

Pianoroll tests cover edge cases, round-tripped score/event-score (including the real FL 2026.1.7 event-score fixture
from `Issues178aTests.inc`), riff-machine checks, and C++-derived parity tests from `tests.cpp` (`prtools_*`),
`Round190vqTests.inc` (`round190vq_chopper_group_notes`), and `Rea153Tests.inc` (`rea153_chord_detection_matrix`):
28/28 `pianorolltools` tests pass. GMS tests cover state parsing/offsets and a reference render against golden samples
of the round-39 model (2/3 pass; `gms::tests::reference_render_matches_golden_samples` has a pre-existing `2e-5`
sample difference at index 5000). Run: `cargo test -p lynx-editors`.
