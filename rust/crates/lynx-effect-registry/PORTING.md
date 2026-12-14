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
| `Effects.h` / `Effects.cpp` pure-logic helpers | `src/helpers.rs` (`filter_second_stage_q`, `set_declared_tails`, `declared_tails`, `biquad_tail_samples`, `saved_effect_param_value`, `fl_pan_matrix`, `SQUEEZE_MAX`, `COMPRESSOR_*`, `autopan::*`, `peq::*` including `response_db_lynx` / `response_db`) | Re-exported from `src/lib.rs`. `peq::response_db` returns `None` for FL-law slots (`peqfl` lives in `lynx-dsp`/`lynx-core-d`); `peq::set_solo_band`/`solo_band` (live `Effect` trait object) remain unported. |
| `Effects.cpp` shared mappings (`dbToGain`, `gainToDb`, `fastTanh`, `sinTurns`, `logRange`, parameter mapping block) | `db_to_gain`, `gain_to_db`, `fast_tanh`, `sin_turns`, `log_range`, `param_map::*` | EQ/Compressor/Renaissance/Delay/Reverb/Limiter/Filter/Distortion/Chorus/Utility laws, delay division names, tail sample rounding. |
| `Effects.cpp` small namespaces | `gate::*`, `pitch::*`, `fshift::*`, `lofi::*`, `xover::*`, `rhythm::*`, `pcorr::*`, `vocoder::*` | Gate attack/release, pitch semitones/cents/window, frequency-shift curve, lo-fi hold/levels, crossover Q designs, rhythmic-envelope curve/`value_at`, Pitcher port/range/note laws (`lib.rs` MIDI routing now uses `pcorr`), Vocoder bands/order/raw (raw uses `lynx-dsp-e`'s `fruity_vocoder::control_min`/`control_max`). |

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

Repeated parameter names within one kind (for example EQ's two `Mid`) resolve to the first
occurrence in `param_from_name`; the round-trip test asserts that rule.

## Not ported here

- The effect engines, `processEffectSlot`/DSP, and the `Effect` classes of `Effects.cpp`.
- `formatEffectParam` with a parameter context, remaining branches:
  - (none for Pocket, Fruity Phaser, Ridge/Glow/Hush: all dispatch to Rust helpers in
    `lynx-fx`; other `mixsuite::paramText` kinds in C++ — StrikeShaper, AnvilBus, Corrode,
    Soundboard, Platter, Timeprism, Harmonia, Diptych — have no `StripKind` helper yet.)
  - PEQ is covered by `peq::order_text` / `peq::width_text`.
- `peq::setSoloBand` / `soloBand`: need the live `Effect` object (not in this crate); skipped.

The crate is a workspace member (`rust/Cargo.toml`): `cargo test -p lynx-effect-registry`.
