# Text / encoding audit of the Rust workspace

Read-only review of the crates under `rust/crates` (plus `lynx-core-i`'s own code). Every finding below was checked
against the surrounding code, not only a grep hit. Line numbers are from this tree.

Re-run 2026-12-13: findings 2, 3, 5 and 6 are fixed in their own crates since the first pass; 1, 4 and 7 remain open
outside this crate (read-only here). Four new findings inside `lynx-core-i` (9-12 below) were confirmed by failing
tests first, then fixed here with regression tests.

## Ranked findings

### 1. HIGH (data corruption) - UTF-8 plugin text is decoded one byte per char
`lynx-core-d/src/flwrapper.rs:49-60` (`text`), used live at `:110-112` for `clap_id`, `name` and `path` when
`version >= 9` (`:88` sets `utf8 = true`). The same helper is duplicated at `lynx-formats-e/src/fl_vst2.rs:19-31`
(currently only called with `false`, `:157`).

```rust
if utf8 || c < 0x80 { s.push(c as char); }   // every UTF-8 byte becomes a code point
```

What breaks: a UTF-8 name is turned into Latin-1 mojibake, so a plugin called "Kické" is shown and stored as
"KickÃ©" (and `path` is then wrong for file lookup). The comment says "UTF-8 from version 9 on", so the intent is a
real UTF-8 decode.

Concrete input: name bytes `4B 69 63 6B C3 A9` -> `"KickÃ©"` instead of `"Kické"`.

Fix: for `utf8`, cut at the first NUL and `String::from_utf8_lossy(&p[..n]).into_owned()`; keep the Latin-1 branch
for older versions (as `char::from_u32`). Apply the same fix to `fl_vst2.rs`.

### 2. HIGH (panic) - project picker slices a file name at a non-char boundary
`lynx-ui-o/src/project_names.rs:60-61`:
```rust
if name.len() > extension.len() && name[name.len() - extension.len()..].eq_ignore_ascii_case(extension) {
    name.truncate(name.len() - extension.len());
}
```
What breaks: `name.len() - extension.len()` is a byte index that can fall inside a multi-byte character, and the
slice panics before the comparison runs.

Concrete input: chosen file `/tmp/日本語` (name `日本語`, 9 bytes) with extension `.lynx` (5): index `9 - 5 = 4` is
inside `本` -> `byte index 4 is not a char boundary`.

Fix: guard with `name.is_char_boundary(name.len() - extension.len())` (extension is ASCII), or compare the last
`extension.len()` bytes with `as_bytes()` and only then truncate.

### 3. HIGH (panic) - `with_project_extension` has the same slice
`lynx-core-f/src/project_safety.rs:685`:
```rust
if name.len() >= extension.len() && name[name.len() - extension.len()..].eq_ignore_ascii_case(extension) {
```
What breaks: identical non-boundary panic; this runs on project names from the command line and the open/save path.

Concrete input: `with_project_extension("日本語", ".lynx")` -> panic at byte 4.

Fix: as above (`is_char_boundary`, or byte-wise suffix compare).

### 4. MEDIUM (panic + wrong path) - plugin path resolved with indices from a lowercased copy
`lynx-core-d/src/flplugindb.rs:486-488` (and the same pattern at `:466-467`, `:482`), with `lower` at `:26`
(`s.to_lowercase()`).

a) `&l[1..9]` / `l[9..]`: `l` is a lowercased path; index 9 can split a multi-byte character.
Concrete input: `C:\abcde日x` -> byte 9 is inside `日` -> panic.
Fix: `l.get(1..9) == Some(":\\users\\")` and `l.get(9..)` (or split on `\`).

b) Indices found in `l` are then used on `path` (`path[end..]`, `path[il + ...]`). `to_lowercase()` can change byte
length (`İ` U+0130 -> `i` + U+0307), so the two strings are no longer aligned.
Concrete input: any path containing `İ` before `\image-line\` -> the slice starts one byte late (wrong path, or a
panic if it lands mid-character).
Fix: match case-insensitively on `path` itself (`eq_ignore_ascii_case` per component, or ASCII-lowercase a byte
copy of the same length), never index one string with offsets from another.

### 5. MEDIUM (round-trip corruption) - toolbar layout escape/unescape mangles non-ASCII
`lynx-ui-n/src/toolbar_layout.rs:860-874` (`escape` pushes `c as char` per byte) and `:876-902` (`unescape` pushes
`u8 as char`). Used for panel ids/names at `:962-964`, `:982-983`, `:1061`, `:1079`.

What breaks: non-ASCII text is expanded to two Latin-1 chars on save and never comes back.
Concrete input: `unescape(escape("Café"))` -> `"CafÃ©"`.
Fix: iterate `input.chars()` in `escape` (escape only ASCII specials and control chars), and in `unescape` collect
bytes then `String::from_utf8_lossy` - or escape every byte >= 0x80 as `%XX`. Add a non-ASCII round-trip test.

### 6. LOW (panic) - hidden-folder check slices a path at a root length that may not be a boundary
`lynx-ui-b/src/browser/view.rs:234-235`:
```rust
if !root.is_empty() && path.len() > root.len() && path[..root.len()].eq_ignore_ascii_case(root) {
```
What breaks: when `root` is not actually a prefix (it is compared case-insensitively), `root.len()` can fall inside
a character of `path`.
Concrete input: `path = "/tmp/é"`, `root = "/tmp/x"` -> `path[..6]` panics.
Fix: `path.get(..root.len()).is_some_and(|p| p.eq_ignore_ascii_case(root))` then `path.get(root.len()..)`.

### 7. LOW (test-only panic) - `to_str().unwrap()` on paths
`lynx-app/src/lib.rs:615, 637, 659, 675, 681`, `lynx-tools-d/tests/poizonerender.rs:31, 63`,
`lynx-tools-e/tests/recbench_parity.rs:29`, `lynx-tools-e/tests/recbench.rs:37, 63, 76, 101`,
`lynx-tools/tests/flpdump_parity.rs:35`, `lynx-tools/tests/flpdump.rs:46`.
What breaks: tests panic when the temp/workspace path is not valid UTF-8 (possible on Linux with a non-UTF-8
`TMPDIR`). Not a product bug.
Concrete input: `TMPDIR=$'/tmp/\xff' cargo test`.
Fix: `to_string_lossy()` or `expect("a UTF-8 test path")`.

### 8. INFO - case folding
Rust's `to_lowercase` is locale-independent (no Turkish-i bug), but it does full case mapping and can *change byte
length* (`İ`, `ẞ`, ligatures). It is safe where both sides are folded only for comparison (e.g.
`lynx-core-d/src/flpaths.rs:39`), and unsafe where its length feeds an index (finding 4) or a `truncate`. Prefer
`to_ascii_lowercase`/`eq_ignore_ascii_case` for file names and paths.

## Checked and found correct

- **JSON escaping**: `lynx-platform/src/theme_settings.rs:414-424` and `lynx-app/src/project_file.rs:128-142` both
  escape `"`, `\`, `\n`, `\r`, `\t` and other control chars as `\uXXXX`. No `serde` shortcut anywhere.
- **CSV**: `lynx-core/src/adr.rs:102-115` (RFC 4180 quoting) and `:324-398` (BOM, separator detection, header
  aliases) are correct; the CSV round-trip is tested at `:558-561`.
- **String slicing** at `lynx-core-d/src/flkeys.rs:273`, `lynx-core-j/src/video_player.rs:500-559`,
  `lynx-ui-e/src/browser_tags.rs:382-411`, `lynx-ui-o/src/export_naming.rs:176-198`,
  `lynx-formats/src/xml.rs:236` and `lynx-core-d/src/flplugindb.rs:78-93` is guarded or uses ASCII-delimiter
  indices, so it stays on char boundaries.
- **`from_utf8_lossy`** in `lynx-formats/src/zip.rs:151`, `lynx-midi/src/midi_file_io.rs:114`,
  `lynx-engine-host/src/midi_file_io.rs:117-119` and `lynx-formats/src/band_format.rs` is used for binary metadata
  where the C++ also replaces invalid sequences; no exact-decode intent is lost there.
- **Windows paths**: `lynx-engine-d/src/project_package.rs:66-69`, `lynx-ui-b/src/browser/user_folders.rs:9` and
  `lynx-ui-o/src/project_names.rs:23-26` check length before indexing drive letters.

### 9. FIXED (panic) - `menu_squeeze` overflowed i32 and panicked in `f64::clamp`
`lynx-core-i/src/text_fit.rs` (`menu_squeeze`): `room - panels - 8 - padding - items` in i32, then
`.clamp(min_scale, 1.0)`, which panics when `min_scale` is NaN or `> 1.0`.
Concrete inputs: `menu_squeeze(i32::MAX, -1, 100, 0, 0, 0.9)` (overflow) and `menu_squeeze(1000, 0, 100, 0, 0, 1.5)`
/ `f64::NAN` (clamp panic).
Fix: i64 arithmetic for `free`; the bound is sanitised (`NaN -> 1.0`, otherwise clamped to `[0.0, 1.0]`), so valid
call sites (0.9, 1.0) are unchanged and the result always stays in `[0, 1]`. Regression:
`extreme_inputs_never_panic_and_the_scale_stays_in_range`.

### 10. FIXED (panic) - `Vertical::extent` overflowed i32 on hand-built metrics
`lynx-core-i/src/font_metrics.rs:26-28`: `hhea_ascent - hhea_descent` in i32. `read()` only produces s16-range
values, but `Vertical`'s fields are public, so `i32::MAX - i32::MIN` panicked in debug builds.
Fix: compute the difference in i64. Regression: `arbitrary_unicode_and_extreme_metrics_never_panic`;
monotonicity in ascent/descent/em is covered by `extent_is_monotonic_and_extreme_fractions_do_not_panic`.

### 11. FIXED (panic + wrong result) - `with_vertical_extent` overflowed on extreme fractions
`lynx-core-i/src/font_metrics.rs` (`with_vertical_extent` / its `split` closure): `target.round() as i32 - a`
overflows when a huge/infinite fraction saturates the casts on opposite sides, and `-b` could overflow too.
Concrete input: a font with a negative hhea ascent (e.g. ascent `-500`, descent `-1000`) at fraction
`f64::INFINITY` (or `1e9`) panicked with an arithmetic overflow. NaN/Infinity also slipped past the
`em_fraction <= 0.0` check and returned a silently truncated copy instead of "not a font".
Fix: non-finite fractions now return empty like a non-font; the split is computed and clamped in i64/f64.
Hardening in the same pass: `u16_at`/`u32_at`/`put16` are bounds-checked and `table()` uses `checked_add`
for `offset + min_length` (no reachable panic on 64-bit before, but the helpers no longer index unchecked).
Regression: `extent_is_monotonic_and_extreme_fractions_do_not_panic`, `arbitrary_unicode_and_extreme_metrics_never_panic`.

### 12. FIXED (panic, test code) - the 190ul finder indexed a missing argument list
`lynx-core-i/tests/text_fit_190ul.rs` (`squeezes`): for `setMinimumHorizontalScale` the scale argument index is
unconditionally 0, but `call_arguments` returns an empty `Vec` for an unterminated call, so `args[0]` panicked.
Concrete input: `squeezes("label.setMinimumHorizontalScale (0.7f", "a")`.
Fix: only flag when the index is in range (`scale_arg < args.len()`); an unterminated call flags nothing.
Regression: `unterminated_calls_are_not_flagged_and_never_panic`, plus `arbitrary_unicode_never_panics_the_finder`
(2000 generated fragment-spliced strings through `squeezes`/`literal_below_one`/`call_arguments`/`trimmed`).

## This crate (`lynx-core-i`), status after the re-run

`src/font_metrics.rs` and `src/text_fit.rs` handle no `&str` text (numbers and font bytes), so the UTF-8-specific
classes above (byte-per-char decoding, non-boundary slicing, case-fold length changes) do not arise; findings
9-11 are the numeric-overflow/panic equivalents, and 12 is in the lint test's own text scanning. All are fixed
with regression tests. `caption_fit` needs no change: its float comparisons never panic (NaN widths fall through
to `SmallFace`/`TwoLines`), now covered by an arbitrary-bit-pattern property test. The TextFit190ul lint test
stays green (`no_text_is_squeezed_to_fit` still scans the real C++ tree).

## Remaining outside this crate (read-only in this pass)

- Finding 1 (`flwrapper.rs:49-63,110-112` byte-per-char UTF-8 decode): still open. The `fl_vst2.rs` duplicate
  named in the first pass no longer exists at that path.
- Finding 4 (`flplugindb.rs:463-489` lowercased-copy indices used on `path`, `l[1..9]`/`l[9..]`): still open.
- Finding 7 (test-only `to_str().unwrap()` on paths, e.g. `lynx-app/src/lib.rs:672,694,716,732,738,745`):
  still open, test-only.
- Findings 2, 3, 5, 6: fixed upstream (`project_names.rs:60-66` `is_char_boundary` guard,
  `project_safety.rs:684-689` ASCII-lowercase `ends_with`, `toolbar_layout.rs:860-904` char-wise escape +
  lossy byte unescape, `browser/view.rs:238-240` `get(..root.len())`); verified, no change needed here.
