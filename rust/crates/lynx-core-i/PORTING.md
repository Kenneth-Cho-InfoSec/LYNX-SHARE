# lynx-core-i porting notes

Owned C++ sources: `src/core/Lyrics*`, `Text*`, `Font*` (round 190ch / 190ir / 190oo / 190ul / 190us).

## Ported here

| C++ | Rust | Tests |
| --- | --- | --- |
| `src/core/FontMetrics.h` | `src/font_metrics.rs` (`Vertical`, `read`, `with_vertical_extent`, `DEJAVU_SANS_EXTENT`) | `Bugs190irTests.inc`: `bugs190ir_font_metrics_set_the_extent_and_keep_the_ratio`, `bugs190ir_bundled_open_sans_is_read` |
| `src/core/TextFit.h` | `src/text_fit.rs` (`menu_squeeze`, `CaptionFit`, `caption_fit`) | `TextFit190ooTests.inc`: `textfit190oo_menu_squeeze_keeps_the_panels_at_1920` (TextFit part), `textfit190oo_knob_captions` |
| `src/core/UiFontChoice.h` | `src/ui_font_choice.rs` (`choose_ui_font`) | `UiFont179aTests.inc`: `uifont179a_saved_font_is_used_when_installed`, `uifont179a_missing_or_blank_font_means_the_default` |
| `tests/TextFit190ulTests.inc` (lint) | `tests/text_fit_190ul.rs` (scans the C++ tree read-only, same rules) | `textfit190ul_the_finder_sees_a_squeeze`, `textfit190ul_no_text_is_squeezed_to_fit` |

Property tests (no proptest dependency: a small LCG generates the cases):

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
- `text_fit::tests::width_monotonicity_holds_in_every_argument` - `menu_squeeze` non-increasing in text width,
  panels, padding and items, non-decreasing in room; `caption_fit`'s `Normal` persists as the box widens (and
  non-`Normal` persists as the caption widens or `min_scale` grows).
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
here, `FontPreview`, `Lyrics` and `TextSize` in `lynx-platform`. Nothing is left unported.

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

## Status

`cargo test -p lynx-core-i`: 16 passed, 0 failed (12 unit, 4 lint). No `todo!()` or stubs (grep-verified
outside the pre-existing PORTING.md mention). The crate has no dependencies (the unused `lynx-core`
dependency was removed).
