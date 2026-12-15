# lynx-midi

Port of the MIDI sources that need no UI, with the key and scale helpers they use.

## Ported

| Rust module | C++ source | Notes |
|---|---|---|
| `src/midi_import.rs` | `src/core/MidiImport.{h,cpp}` | track / channel / controller selection, zero-velocity notes, JUCE-style note pairing, groups, MIDI Out import lanes, tempo lane, key markers, piano-roll and whole-file import |
| `src/midi_file_io.rs` | `src/engine/MidiFileIo.{h,cpp}` | own SMF reader/writer (VLQ, running status, meta events, sysex / escape, all channel messages, tempo map, time and key signatures, track names), JUCE's track preparation, project and channel import, pattern/song export, arrangement notes |
| `src/keyregions.rs` | `src/core/KeyRegions.h`, `src/core/ProjectKey.h`, `src/core/NoteTools` scale table, `src/core/FlpImport.cpp` / `FlpExport.cpp` key markers, `src/ui/PianoRollComponent.cpp` key menu / degree ghost state | FL reference scales, LYNX's own scale list, project key, key markers/regions/spans, MIDI key signatures and `Key: <name>` marker text, key changes and song key markers, FL mask fields, degree chords/numerals, grid clip keys, loop shift, clip retuning on a key change, `.flp` key-marker fields through `lynx-formats`' FLP model, key-menu and chord-ghost state, menu/stamp action state machine, and `KeyGuess.h` ("guess from notes": pitched-channel filter, length-weighted pitch-class histogram, scored candidates over the common scales) |
| `src/notetools.rs` | `src/core/NoteTools.{h,cpp}` (all of it) | `inScale`, `snapToScale`, `stepOnScale`, `snapNotesToScale`, `moveKeysOnScale`, `KeyRows` (`keyRows`, `keyRowsOf`, `step`), `generalMidiDrumName`, `euclideanHit`, the per-note levels and graph lanes (`levelValue`/`setLevelValue`, `levelText`, `graphValue`/`setGraphValue`, step-level names), `chordsOf`, `strum`, `arpeggiate`, `flip`, `randomise`, `scaleLevels` / `flLevelScale` (FL's Center/Tension law), `limit` with `limitRestrictions` / `limitAllowedKeys` (FL's `Chords.map` list), the `euclidean` writer, `humanize`, `repeatNotes`, and the Select-menu / group / chance-group helpers |
| `src/midi_out.rs` | `src/core/MidiOut.cpp` `MidiOutDevice`, `makeInstrument`, `requestReset` | the engine-facing MIDI Out `Instrument` on `lynx-instruments`: knob / program / reset message generation, automation-forced controls, pan / volume / pitch levels, hardware-port note and controller queue |
| `src/midigen.rs` | `src/core/MidiGenerate.{h,cpp}` pure logic | Rhythm (pattern count / unranking, accented, split and repeated hits), Seed (seeded random notes, voices, scale), Shape (level interpolation, rate, tie, density, jitter, scale snap), Stacks (chord bank, the LYNX bank, `.stacks` reader, degree keys, inversions, chord names, sequence playback), Euclidean, the tool chooser, and range replacement. The settings structs and their text encoding are `lynx-core::midigen` (`MidiGenerateOptions.h`). |
| `src/safewrite.rs` | `src/engine/SafeWrite.h` | checked write: temporary file beside the target, every write checked, flush + fsync, size check, then the move; translated reasons; handed stream (`writeWithHandedStream`), `CheckedFileStream`, `copyFile`, `writeText` |

Dependencies: `lynx-core` (song model, MIDI Out state, note names), `lynx-formats` (the FLP
reader / writer's `Project` / `TimeMarker`) and `lynx-instruments` (the `Instrument`
framework). The MIDI Out state layout and CC → parameter mapping stay in
`lynx-core::midiout`; the engine-facing device is here.

## Behaviour notes

- The SMF reader reproduces `MidiFile::readFrom`'s preparation: stable timestamps sort, note
  ons moved after the note offs of the same key at their timestamp, and `updateMatchedPairs`
  (a second note on of a still-open key gets a synthetic note off at its own timestamp).
- Running status is kept across meta and sysex events, as JUCE does. Sysex (including split
  `0xF0` / `0xF7` packets and escapes carrying realtime bytes) is skipped by length, so it
  never desynchronises the events after it.
- PPQ files map ticks linearly to LYNX's 960 PPQ. SMPTE files are turned into seconds with
  their frame rate and sub-frame resolution, then into quarter-note ticks through the file's
  tempo map (a tempo change is applied at its own SMPTE time). The C++ reader converted
  seconds at a fixed 120 BPM; this is deliberate and is checked by the SMPTE tests.
- `savePattern` / `saveSong` write through `safewrite`, with the C++ message
  `Not written: <reason>. <file> was not changed.`
- `reasonOfShortWrite` asks the volume's free space through `statvfs` on 64-bit Linux,
  macOS and the BSDs; elsewhere there is no volume-stat API in this crate and it falls back
  to the generic text.
- `.flp` time markers keep FL's raw root / scale / out-of-scale mask. Import converts FL's
  scale index to LYNX's (`flMenuScaleIndex`, the 17/18, 27/28, 32/33 swaps); a marker whose
  mask names no scale becomes Default (`-1`) or Black notes (`-2`), as in `FlpImport`. The
  round-trip test writes the `.flp` with `lynx-formats`, reads it back and compares the
  resulting `Marker` model.
- LYNX extra: in pattern mode `saveSong` also writes the current pattern's Tempo lane as its
  tempo map, so an exported file imports back and exports to the same bytes.
- MIDI 2.0 / UMP: the C++ reads and writes MIDI 1.0 Standard MIDI Files only (no UMP or
  MIDI 2.0 packet code exists), so none is ported here.
- The MIDI Out device is a single-threaded Rust model (no C++ atomics / heap snapshot):
  `configure` takes the channel state, and `take_midi_messages` produces the same messages
  in FL's order.
- MIDI Out keeps the full `i32` control range: the wanted / sent values are `i64`, so
  `i32::MIN` is a real value and not the "unset" marker. A live pitch whose scaled bend does
  not fit an `int` falls back to the centre (the C++ cast would overflow). With "Send pan,
  volume and pitch" off, a reset sends the pan / volume / bend levels but not the pitch
  bend range RPN.

## Tests

`cargo test -p lynx-midi` runs 136 unit tests and 30 integration tests, all green:

- MIDI import: `midi_import_selection` (Rea146b), `midi_tempos_become_tempo_events`,
  `event_lane_takes_the_chosen_controller` (Issues178a), `midi_out_channels_fill_fls_lanes`
  (MidiOut167i), `meter_round_trips_through_midi` (Follow190fg),
  `midi_import_makes_key_markers` (KeyRegions190nu), `midi_signatures`,
  `markers_keep_their_key_name_and_state`;
  C++ edge cases: `note_pairing_is_fifo_per_key_track_and_channel`,
  `zero_velocity_notes_open_and_close_like_the_cpp`,
  `controller_lane_needs_a_note_group_and_keeps_one_event_per_tick`,
  `controller_events_realign_to_the_first_note_or_event`,
  `tempo_conversion_clamps_bad_input`, `import_meter_skips_units_fl_cannot_name`,
  `import_realign_moves_by_the_first_note_only`,
  `channel_import_merges_the_controller_lane_in_tick_order`,
  `midi_out_lanes_keep_one_event_per_tick_and_split_targets`,
  `key_markers_skip_invalid_scales_and_keep_the_project_key`,
  `import_reports_an_empty_selection_and_a_missing_channel`
- SMF: `parses_meta_running_status_and_channel_messages`,
  `writes_and_reads_tempo_meter_and_notes`, `pattern_round_trips_through_a_file`,
  `every_channel_message_parses_after_a_write`, `running_status_survives_meta_and_sysex`,
  `nrpn_rpn_14_bit_and_pitch_bend_round_trip`, `tempo_changes_of_every_track_are_in_time_order`,
  `zero_length_tracks_unknown_chunks_and_riff_wrapping`, `smpte_without_tempo_events_uses_seconds`,
  `smpte_timestamps_go_through_seconds_and_the_tempo_map`,
  `overlapping_same_key_notes_pair_as_juce`, `same_tick_note_offs_are_moved_before_note_ons`,
  `a_second_note_on_gets_a_synthetic_note_off`, `malformed_files_never_panic`,
  `malformed_tracks_never_panic`, `song_export_import_export_is_byte_stable`,
  `parser_survives_truncations_and_byte_flips` (3000 deterministic truncation / flip /
  splice cases), `generated_messages_round_trip` (500 generated tracks of every message type),
  `generated_multi_track_files_round_trip` (100 generated multi-track files)
- MIDI export: `midi_export_notes_follow_the_playlist` (Rea139), `midi_export_writes_what_plays`
  (Iss158), `save_errors_are_translated_and_name_the_file`
- Key / scale: `a_key_region_replaces_inside_and_restores_at_its_end`,
  `spans_take_the_last_marker_at_a_tick`, `keys190nu_markers_and_spans`, `fl_masks_round_trip_a_key`,
  `degree_chords_follow_the_scale`, `numerals_names_and_flats`, `clip_keys_and_loop_shift`,
  `setting_the_project_key_retunes_following_clips`,
  `fl_reference_scales_map_onto_lynxs_list`, `key_markers_on_a_plain_list`,
  `fl_menu_indices_are_swapped_both_ways`, `flp_key_markers_keep_their_key_and_mask`,
  `flp_project_lookup_and_project_key`, `flp_key_markers_round_trip_through_the_reader_and_writer`,
  `key_menu_state`, `degree_ghost_state`, `select_root_and_scale`, `snap_toggle_and_apply`,
  `scale_snap_and_steps`, `snapping_notes_uses_valid_sorted_indices`, `key_rows_fold_and_step`,
  `scale_and_snap_cover_every_key`, `key_rows_step_edges`,
  `key_rows_tables_cover_every_scale_and_an_empty_list`, `move_keys_on_scale_originals_and_bounds`,
  `select_helpers_ties_and_boundaries`, `group_and_chance_edges`, `euclidean_hits_wrap_and_clamp`,
  `key_rows_step_saturates_at_the_extremes`,
  `song_key_markers_follow_the_clips` (KeyRegions190nu),
  `keyguess_major_minor_modes`, `keyguess_edges`, `keyguess_short_names` (KeyGuess184a: C major /
  A minor / D Dorian / G Mixolydian / E harmonic minor tops, drums-only and wrong-note edges,
  muted notes skipped, held-note weighting, short scale names),
  `keyguess_random_invariants`, `keyguess_uniform_ties_are_stable`,
  `keyguess_extreme_keys_do_not_overflow` (160 seeded random songs: pitched channels, histogram
  keys/total recomputed from a snapshot, deterministic guesses, song unchanged, all 120 common
  candidates with recounts and finite scores, stable tie order; uniform pitch classes; extreme keys);
  note tools: `p2_note_levels_roundtrip`, `p2_strum_and_flip_and_chords`, `p2_arpeggiate_directions`
  (WorkflowP2), `p2_randomise_scale_levels_and_limit`, `curves_level_scaling_and_randomise_bipolar`
  (Curves190bw: the exact `flLevelScale` cases, Mod X/Y + Release randomise draws, Bipolar-off),
  `curves_limit_and_restrictions` (Curves190bw/190ct: the limiter's Above/Under/Alternate ties, wrap,
  transpose folding, the 89-entry `Chords.map` list and its allowed keys), `rea143_euclidean_humanize_and_repeat`
  (Rea143a: the Euclidean writer with per-cycle accents, chord-together humanize, the note repeater)
- MIDI generators (round 190fm): `rhythm_patterns`, `rhythm_writes_the_pattern`,
  `seed_random_notes`, `shape_follows_the_levels`, `stacks_chords`, `stacks_user_chord_bank`,
  `euclid_and_generate`, `generate_replaces_the_range`, `generator_edge_clamps`,
  `read_chord_bank_errors_and_limits`, `stack_keys_inversion_cycles_and_root_clamps`,
  `defaults_match_the_cpp_oracle` (the
  exact notes of the defaults, dumped from the C++ build: seed, shape, stacks, euclid, rhythm
  and the C chord name); C++ edge cases: `rhythm_split_accent_and_shift_edges`,
  `seed_clamps_voices_duration_and_scale`, `shape_tie_needs_a_note_and_ends_at_the_range`,
  `stack_degrees_wrap_and_the_octave_clamps`,
  `stack_keys_dedupes_the_scale_and_names_unknown_chords`,
  `read_chord_bank_prefixes_and_adjacent_numbers`,
  `stacks_empty_sequence_and_offset_clamp`,
  `write_generated_clamps_and_maps_duplicates`, `stacks_stop_after_4096_chords`,
  `euclid_clamps_steps_density_and_rotation`, `stack_inversions_dedupe_after_the_clamp`,
  `shape_rate_boundaries_and_a_scale_outside_the_range`, `stacks_use_the_meter_bar_and_a_minimum_length`,
  `read_chord_bank_skips_an_empty_rule`, `seed_velocity_range_clamps`
- SafeWrite: `reasons_are_translated`, `a_good_write_replaces_the_target`,
  `a_failed_write_leaves_the_target_untouched`, `an_unwritable_folder_is_reported`,
  `text_line_endings_follow_juce`, `a_handed_writer_may_seek_back_to_its_header`,
  `a_handed_writer_that_fails_leaves_the_target`,
  `the_checked_stream_keeps_its_failure_after_it_is_gone`, `copy_file_copies_the_bytes`
- MIDI Out parity (`tests/midi_out_parity.rs`, MidiOut167i): `state_round_trips_and_reads_old_layouts`,
  `import_track_state_is_fls_miditrack_fst`, `control_messages_are_fls`, `reset_sends_fls_order`,
  `program_messages_send_the_patch`, `song_target_value_activates_a_control`,
  `a_preset_folder_round_trips_through_fst` (a synthetic preset folder; FL's real one needs
  the installed FL resources)
- MIDI Out device (`src/midi_out.rs`): `a_new_instrument_sends_its_setup_and_knob_changes`,
  `hardware_notes_pair_each_off_with_its_on`; C++ edge cases in `tests/midi_out_device.rs`:
  `pre_configure_inputs_wait_for_the_state`,
  `colour_is_consumed_by_rejected_notes_and_release_order`,
  `hardware_toggle_keeps_or_resets_the_chunk_position`

## Remaining

- The KeyRegions / ProjectKey UI drawing (ruler painting, Chord stamp ghost drawing, the menus
  themselves) belongs to the editors; this crate keeps their state and actions.
- The `.flp` writer side of key markers is in `lynx-formats`' FLP export.
- `moveKeysOnScale` and the marker/key helpers use safe index checks where the C++ assumes
  valid indices. `KeyRows::step` saturates an extreme row count, where the C++ `int`
  arithmetic would overflow.
- `loadSong` takes a path; there is no UI file chooser here.
- `midigen::write_generated` has a local `replace_notes`: `miditools::replaceNotes` is in
  `lynx-core-h`, which depends on this crate, so the dependency cannot point back.
- The generator panels and the project's `midiGenerate` wiring stay in the editors; the
  settings model and its saved text are in `lynx-core::midigen`.
- MidiTools and MidiSync are separate editor / engine modules, not part of this crate; their
  `.inc` cases stay in the crates that own them.
- `midi_out_reads_every_fl_preset` still needs FL's installed preset folder for its
  `read >= 40` counts; the read / write / `.fst` mechanics are covered by the synthetic folder
  test. The Song automation part of the instrument test is ported; the full engine render path
  stays in the engine crates.
