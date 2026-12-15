# lynx-core-i porting notes

Owned C++ sources: `src/core/Lyrics*`, `Text*`, `Font*` (round 190ch / 190ir / 190oo / 190ul / 190us),
plus the pure decisions of `src/ui/LabelFont.h` / `src/ui/Theme.cpp` (round 190je) and
`src/ui/UndoNameText.h` (round 190td). `src/ui/KeyText.h` is skipped: already ported in
`lynx-ui-r/src/key_text.rs` over `lynx-platform`'s `keytext` / `keys`.

## Ported here

| C++ | Rust | Tests |
| --- | --- | --- |
| `src/core/FontMetrics.h` | `src/font_metrics.rs` (`Vertical`, `read`, `with_vertical_extent`, `DEJAVU_SANS_EXTENT`) | `Bugs190irTests.inc`: `bugs190ir_font_metrics_set_the_extent_and_keep_the_ratio`, `bugs190ir_bundled_open_sans_is_read` |
| `src/core/TextFit.h` | `src/text_fit.rs` (`menu_squeeze`, `CaptionFit`, `caption_fit`) | `TextFit190ooTests.inc`: `textfit190oo_menu_squeeze_keeps_the_panels_at_1920` (TextFit part), `textfit190oo_knob_captions` |
| `src/core/UiFontChoice.h` | `src/ui_font_choice.rs` (`choose_ui_font`) | `UiFont179aTests.inc`: `uifont179a_saved_font_is_used_when_installed`, `uifont179a_missing_or_blank_font_means_the_default` |
| `src/ui/LabelFont.h` + `labelFont` / `setCondensedLabels` / `savedCondensedLabels` / `saveCondensedLabels` in `src/ui/Theme.cpp` (round 190je; no C++ test) | `src/label_font.rs` (`label_font_choice`, `CondensedLabels`, `saved_condensed_labels`, `condensed_labels_file_text`, `startup_condensed_labels`) | `label_font::tests`: `off_keeps_the_size_and_the_plain_or_bold_kind`, `on_scales_by_1_15_and_takes_the_condensed_kinds`, `saved_choice_is_the_trimmed_text_1`, `setting_the_same_value_changes_nothing`, `startup_is_the_flag_or_the_saved_choice`, `arbitrary_saved_text_and_sizes_never_panic_and_agree_with_the_cpp_rule` |
| `tests/TextFit190ulTests.inc` (lint) | `tests/text_fit_190ul.rs` (scans the C++ tree read-only, same rules) | `textfit190ul_the_finder_sees_a_squeeze`, `textfit190ul_no_text_is_squeezed_to_fit` |
| `src/ui/UndoNameText.h` (`undoStepName`, round 190td; no C++ test of the wrapper -- `inLayout` is `lynx-core`'s `undonames`) | `src/undo_name_text.rs` (`undo_step_name`: non-empty layout name wins, else the translator runs on `(label.text, label.arg)`) | `undo_name_text::tests`: `layout_name_wins_and_the_fallback_never_runs`, `empty_layout_name_falls_back_to_the_translated_text`, `whitespace_layout_name_is_non_empty_and_wins`, `fallback_gets_text_and_arg_verbatim_including_unicode`, `arbitrary_names_never_panic_and_match_the_cpp_choice` |
| `src/core/SoundFont.h/.cpp` pure settings (round 158): `paramInfo`/`readParams`/`defaultParams`/`automatable`/`normalise`/`denormalise`/`displayValue`, the FL Player state (`parseFlPlayerState`/`flParamRange`/`paramFromFl`/`automationFromFl`/`paramsFromFl`), plus the velocity-gain laws (`velocityGain01`/`velocityGain`/`flVelocityGain`, round 190qo) | `src/soundfont_params.rs` (`Param`/`param_info`/`read_params`/`default_params`/`automatable`/`normalise`/`denormalise`/`display_value`/`parse_fl_player_state`/`fl_param_range`/`param_from_fl`/`automation_from_fl`/`params_from_fl`/`velocity_gain01`/`velocity_gain`/`fl_velocity_gain`) | `soundfont_params::tests` (16): `params_roundtrip_like_the_cpp_test`, `automatable_excludes_bank_program_and_send_tracks`, `fl_state_import_like_the_cpp_test`, `fl_automation_half_way_on_attack_displays_297_s`, `velocity_gains_match_the_cpp_laws`, `display_value_covers_every_branch`, `normalise_denormalise_and_read_params_edges`, `extreme_fl_values_never_panic`, `fl_state_versions_path_length_and_trailing_controls_match_the_cpp`, `version_gated_fl_fields_stay_default_and_clamp_like_the_cpp`, `fl_param_table_ranges_and_automation_endpoints_match_the_cpp`, `param_from_fl_boundaries_and_display_edges_match_the_cpp`, `params_from_fl_preset_and_send_track_edges_match_the_cpp`, `display_value_seconds_switch_and_printf_edges_match_the_cpp`, `fl_state_failures_and_preset_sort_stability_match_the_cpp`, `param_from_fl_clamps_and_midpoints_match_the_cpp` - derived from `SoundFont158Tests.inc` (`soundfont158_params_roundtrip`, the pure part of `soundfont158_fl_state_import`, the FL-law ratio in `soundfont158_velocity_layers_and_presets`). Font parsing/categories/`findPreset` already live in `lynx-core-g`; the voice engine, `FontLibrary` and `makeChannel`'s `ChannelDef` stay with their owners. |

Property tests (no proptest dependency: a small LCG generates the cases):

- Trim pin (batch 6, JUCE-verified batch 7): the trim set is not one set. `UiFontChoice.h` has its
  own `isSpace` lambda (space/tab/CR/LF only) and `ui_font_choice` keeps exactly that
  (`edge_characters_outside_space_tab_cr_lf_are_never_trimmed`). `savedCondensedLabels` uses JUCE
  `String::trim()`, whose set in JUCE 8.0.4 is space + chars 9..=13 (tab, LF, VT, FF, CR):
  `CharPointer_UTF8::isWhitespace` (`juce_CharPointer_UTF8.h:458`) calls the wide overload
  `iswspace` (`juce_CharacterFunctions.cpp:76-79`), the char overload is the same set
  (`c == ' ' || (9 <= c <= 13)`, `:71-74`), `String::trim` is at `juce_String.cpp:1686`, and the
  UTF-8 pointer is the default (`JUCE_STRING_UTF_TYPE 8`, `juce_core.h:200-201`). LYNX sets no
  locale (no `setlocale` in `src/`, no `JUCE_STRING_UTF_TYPE` override in `CMakeLists.txt`) and no
  `JUCE_STRING_UTF_TYPE`, so the process "C" locale applies and `iswspace` above 127 is false:
  NBSP/ZWSP/ideographic/BOM/U+2028/U+2029/NEL stay (`saved_choice_trims_only_the_juce_set`).
  Sweep (batch 8): the only other whitespace sites are test-only - the 190ul finder's
  `trimmed()` already matched its C++ " \t\r\n", but its name-to-`(` skip used
  `u8::is_ascii_whitespace` (no VT) where the C++ regex `\s*` is space + 9..=13; now
  `is_regex_space`, pinned by `finder_spaces_match_the_cpp_regex_and_trimmed_sets`. The oracle
  tests split their ASCII hex/number fields with `split_ascii_whitespace` (was Unicode
  `split_whitespace`; equivalent on the fixtures, exact by construction now).
  `undo_name_text` trims nothing (empty check only). Fixes across batches: `label_font` first used
  `char::is_ascii_whitespace` (adds FF, misses VT), then the wrong explicit set (misses VT+FF);
  now space + 9..=13. Vendoring evidence: JUCE is not vendored in this repo - `CMakeLists.txt:604-609`
  FetchContent-pins `GIT_TAG 8.0.4`, and `build-cpp/` holds no `_deps` JUCE source; the lines above
  were verified against the upstream `8.0.4` tag (and a local checkout at the same tag). Re-verify
  if the pin moves.
- Case pin (batch 9): no module here folds case, and none should. `choose_ui_font` passes the name
  to its predicate verbatim; the C++ caller (Theme.cpp `applyInterfaceFont`) uses JUCE
  `StringArray::contains` with default `ignoreCase = false` - exact case-sensitive `String ==`.
  Pinned by `ui_font_choice::tests::font_name_case_is_preserved_and_never_folded_here` (mixed case,
  Turkish İ/i, ß/SS, accented É/é: predicate sees the original, exact match only; an
  ASCII-folding predicate still cannot equate İ/i or ß/ss). Font table tags are `memcmp`-exact
  (`font_metrics::tests::table_tags_match_case_sensitively`: `HEAD`/`HHEA` refuse the font,
  `os/2` reads as a missing OS/2 table); `undo_name_text` compares only emptiness
  (`case_is_preserved_verbatim_on_both_paths`); the 190ul finder's `Width`/`width` check is
  case-exact in both ports (`width_spelling_is_case_exact`).
- `font_metrics::tests::arbitrary_bytes_and_text_never_panic` - arbitrary bytes, arbitrary Unicode text read as
  bytes, and degenerate fractions (`0`, negative, NaN, infinity) never panic `read` / `with_vertical_extent`.
- `font_metrics::tests::arbitrary_unicode_and_extreme_metrics_never_panic` - LCG-generated arbitrary Unicode
  scalar strings (controls, NUL, unassigned) as font bytes, and hand-built `Vertical`s with any i32 fields,
  never panic `read` / `with_vertical_extent` / `extent()` (regression: `i32::MAX - i32::MIN` in `extent()`).
- `font_metrics::tests::extent_grows_with_the_ascent_and_scaling_keeps_the_ratio` - `extent()` is monotonic in the
  ascent, and `with_vertical_extent` reaches the asked extent while keeping the ascent : descent ratio.
- `font_metrics::tests::extent_is_monotonic_and_extreme_fractions_do_not_panic` - `extent()` monotonicity in
  ascent, descent and units-per-em over generated metrics; extreme fractions (negative ascent at infinite /
  huge fraction) never panic, and non-finite fractions return empty (regression: overflowed `target - a`).
- `text_fit::tests::menu_squeeze_stays_in_range_and_falls_with_a_longer_menu` - the scale is in
  `[min_scale, 1]` and non-increasing as the menu text grows.
- `text_fit::tests::extreme_inputs_never_panic_and_the_scale_stays_in_range` - raw i32 inputs and `min_scale` of
  NaN/infinity/negative/`> 1` never panic `menu_squeeze` (regression: i32 overflow, `clamp` panic) and the result
  stays in `[0, 1]`; arbitrary f32 bit patterns never panic `caption_fit`.
- `tests/oracle_parity.rs::rust_matches_the_cpp_oracle` - differential check against the real C++ headers: 200
  `menuSqueeze` cases (exact f64 bits), 200 `captionFit` cases and 80 synthetic font files (read fields and every
  `withVerticalExtent` output byte) generated by compiling `src/core/FontMetrics.h` / `src/core/TextFit.h`; the
  vectors are in `tests/data/oracle_vectors.txt`.
- `tests/oracle_parity.rs::uifont_choice_matches_the_cpp_oracle` - 597 `chooseUiFont` cases (exact-match,
  always-installed and never-installed predicates; ASCII whitespace, empty strings, Unicode names) generated by
  compiling `src/core/UiFontChoice.h`; the vectors are in `tests/data/uifont_oracle_vectors.txt`.
- `ui_font_choice::tests::arbitrary_names_never_panic_and_return_the_trimmed_name_or_empty` - 2000 generated names
  never panic; the result is empty or exactly the trimmed name, and the installed check runs at most once, only
  when the trimmed name is non-empty, and always with the trimmed name.
- `ui_font_choice::tests::only_ascii_space_tab_cr_lf_are_trimmed_and_trimming_is_idempotent` - 500 generated
  names: trimming is idempotent, removes only ` `, `\t`, `\r`, `\n` (Unicode whitespace stays), and the result has
  no leading/trailing ASCII whitespace.
- `text_fit::tests::width_monotonicity_holds_in_every_argument` - `menu_squeeze` non-increasing in text width,
  panels, padding and items, non-decreasing in room; `caption_fit`'s `Normal` persists as the box widens (and
  non-`Normal` persists as the caption widens or `min_scale` grows).
- `text_fit::tests::menu_squeeze_matches_the_toolbar_layout_inline_formula` /
  `text_fit::tests::caption_fit_agrees_with_the_frame_knob_split_rule` - cross-crate duplicate pins
  (see Duplicate audit): the inline toolbar formula and FrameKnob's split caption rule agree with
  the canonical ports on generated finite inputs, including the exact-fit boundary.
- `soundfont_params::tests::extreme_fl_values_never_panic` - FL raw values at `i32::MIN`/`i32::MAX` never panic
  (regression: `raw * 1000` overflowed i32 in `param_from_fl`'s LFO-amount case; computed in i64 now), and
  non-finite parameter values read as the defaults. Send targets use `saturating_add(1)` (a parsed FL state holds
  any i32; the C++ then clamps to 125), pinned by `params_from_fl_preset_and_send_track_edges_match_the_cpp`.
- `text_fit_190ul::arbitrary_unicode_never_panics_the_finder` /
  `unterminated_calls_are_not_flagged_and_never_panic` - 2000 generated strings splicing finder keywords,
  quotes, escapes, comments and arbitrary Unicode never panic the lint helpers; an unterminated
  `setMinimumHorizontalScale(` call has no arguments to flag (regression: `args[0]` panic).

API notes: the C++ default arguments are explicit parameters in Rust (`min_scale` for `menu_squeeze` is 0.9 at
call sites, `min_scale` for `caption_fit` is 1.0). `read` takes a `&[u8]` instead of `(void*, size)`.

The 190ul lint's two `std::regex`es are hand-written matchers in the test with the same rules (identifier + optional
whitespace + `(`, and `^([0-9]*\.?[0-9]+)f?$`), so no regex dependency was added. The test skips when the C++ sources
are not next to the crate, like the C++ one.

## Skipped: already ported in another crate

- `src/core/TextSize.h` → `lynx-platform/src/text_size.rs`
- `src/core/FontPreview.h` → `lynx-platform/src/font_preview.rs`
- `src/core/Lyrics.h` → `lynx-platform/src/lyrics_panel.rs` (with `src/ui/LyricsPanel.cpp`'s pure logic)

## Audit (batch 3)

`src/core` holds five `Lyrics*` / `Text*` / `Font*` files and each has a Rust module: `FontMetrics` and `TextFit`
here, `FontPreview`, `Lyrics` and `TextSize` in `lynx-platform`. Nothing is left unported there.
`src/ui/LabelFont.h` joined this crate for its pure decision (the 1.15 step, kind 0/1 vs 3/4, the saved
`ui-condensed-labels.txt` text, the cache-clear-on-change rule, the `--condensedlabels` start-up rule);
the JUCE font building, the condensed typeface loading and the font cache stay in the C++.
`src/ui/UndoNameText.h` joined for its choice only (layout name if non-empty, else the translated label);
`inLayout` (lynx-core), `layoutstyle::current()` and `tr` stay with their owners, passed in as parameters.
`src/ui/KeyText.h` needed no port: `lynx-ui-r/src/key_text.rs` already carries it.

## Text audit (batch 4)

A read-only audit of the whole Rust workspace (byte slicing, char/byte offsets, lossy decoding, case folding,
Windows paths, JSON/CSV escaping) is in `TEXT_AUDIT.md`, ranked with file:line, a concrete input and a fix for
each finding.

Re-run 2026-12-13: findings 2, 3, 5, 6 are fixed in their own crates; 1 (`flwrapper` byte-per-char UTF-8
decode), 4 (`flplugindb` lowercased-copy indices) and 7 (test-only `to_str().unwrap()`) remain open outside
this crate. Inside this crate the re-run found and fixed four panic-class findings (TEXT_AUDIT.md 9-12):
`menu_squeeze` i32 overflow / `clamp` panic, `Vertical::extent` i32 overflow, `with_vertical_extent` overflow
on extreme fractions (non-finite fractions now return empty), and an out-of-bounds index in the 190ul lint
finder on unterminated calls - each with the regression/property tests listed above. The lint helpers
themselves (`squeezes`, `literal_below_one`, `call_arguments`, `trimmed`) are now covered against arbitrary
Unicode; `caption_fit` needed no change (floats never panic) and gained an arbitrary-bit-pattern test.

## Duplicate audit (batch 5, read-only outside this crate)

One canonical port per behaviour; the hits below are test-local formulas, split re-spellings, settings
fields, or the intended layering, in decreasing drift risk:

- **TextFit - inline formula (test only).** `crates/lynx-ui-n/src/toolbar_layout.rs:1791` recomputes
  `menuSqueeze` as `((room - panels - 8 - padding - items) / 300.0).clamp(0.9, 1.0)` in i32 instead of
  calling `menu_squeeze`. Drift: a C++ change to the free-room terms, the `0.9` floor or the width
  guard would not reach this copy, and its i32 spelling overflows where `menu_squeeze` does not.
  Pinned here by `text_fit::tests::menu_squeeze_matches_the_toolbar_layout_inline_formula`.
- **TextFit - split caption rule.** `crates/lynx-ui-h/src/frame_knob.rs:54` (`normal > knob - 4.0 &&
  has_space`) and `:59` (`height >= 70.0`) together re-spell `captionFit` at `min_scale` 1 with the
  box as `knob - 4`. Drift: the `- 4.0` and the `70.0` height live outside `TextFit.h`; a change to
  either in the C++ must be mirrored by hand, and NaN widths diverge (split rule: not two lines;
  `caption_fit`: not `Normal`). Pinned for finite widths by
  `text_fit::tests::caption_fit_agrees_with_the_frame_knob_split_rule`.
- **KeyText - intended layering, one trim drift.** Canonical core logic is
  `crates/lynx-platform/src/keytext.rs:182` (`chord_label`), `:259` (`action_label`), `:335`
  (`platform_text`); `crates/lynx-ui-r/src/key_text.rs:57-66` adds only the `ui/KeyText.h` wrapper
  (`chord_text_for`), delegating to those. Drift: its `windows_text.trim()` at `:61` is Rust's
  Unicode trim (NBSP, U+3000, U+2028, U+85 trimmed) where the C++ `juce::String::trim()` in the
  "C" locale trims only space + 9..=13 (see the batch-7 trim pin below), so a key text padded with
  e.g. U+00A0 parses as a chord in Rust and takes the `platformText` path in C++.
  Not fixable from this crate (no dependency on either); noted for the owning crate.
- **LabelFont - settings state duplicated.** The switch is stored as a plain bool in two settings
  models, `crates/lynx-ui-c/src/settings_pages.rs:15` (default `:45`) and
  `crates/lynx-ui-g/src/settings.rs:108` (default `:177`), both defaulting off like the C++.
  Drift: neither applies `label_font_choice`'s 1.15/kind rule yet, and a default flip in one model
  would silently disagree with the other. Pinned here by
  `label_font::tests::default_switch_is_off_like_both_settings_models`.
- **UndoNameText - no second wrapper.** The choice lives only in `undo_name_text.rs`;
  `crates/lynx-core/src/undonames.rs:268` (`in_layout`) is the canonical name table and
  `crates/lynx-platform/src/history_panel.rs:17` takes labels precomputed, so no copy of the
  emptiness choice exists elsewhere. Drift risk only if a UI crate inlines its own fallback.
- **FontMetrics, UiFontChoice: single port.** Only this crate matches (plus its oracle test).
  `UiFontChoice`'s name is stored in `crates/lynx-ui-g/src/settings.rs` (`ui_font` field) with no
  choice logic of its own.
- **FontPreview, TextSize: single port, in `lynx-platform`.** `shows_own_name` / `Lru` /
  `CACHE_SIZE` at `crates/lynx-platform/src/font_preview.rs:6,31,84` and `clamp` / `for_role` /
  `scaled` / `bold_for` / `parse_bold` at `crates/lynx-platform/src/text_size.rs:22,27,35,67,75`
  have no second implementation in the workspace (settings models store the raw `text_size` /
  `bold_text` values only). No action.

## Status

`cargo test -p lynx-core-i`: 70 passed, 0 failed (60 unit, 3 differential, 7 lint), 0 doc-tests. No `todo!()` or stubs (grep-verified
outside the pre-existing PORTING.md mention). The crate has no dependencies (the unused `lynx-core`
dependency was removed). Set `TMPDIR` outside `/tmp` if the host's temp quota makes rustdoc fail to write its
argument file; that is an environment limit, not a test failure.
