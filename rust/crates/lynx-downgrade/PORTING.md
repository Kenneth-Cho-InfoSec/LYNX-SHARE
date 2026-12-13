# lynx-downgrade porting notes

Source: `src/engine/ProjectDowngrade.cpp` / `.h` (release-to-release project
document downgrade steps, "Save a copy for an older LYNX").

## Ported

- `Loss` / `Copy` result types.
- The full downgrade step chain (newest first): `0.1.33`, `0.1.32`, `0.1.31`,
  `0.1.30`, `0.1.28`, `0.1.27` (`toRelease0133`..`toRelease0127`) including the
  0.1.30/0.1.28 roll-up helpers and `itemNotesFor0132`.
- Public API: `releases()`, `copy_for_release_json()`, `copy_for_release()`,
  `copy_name()`.
- Track-version pre-pass for copies (`playlistTrackVersions`): inactive versions
  are dropped via a local `keep_active_only` on `lynx_core::Song` (mirrors
  `trackversions::keepActiveOnly`) before the step chain runs.

## Notes

- JSON uses `lynx_platform::theme_settings::{parse, write}` (same JSON shape as
  the project document). Unknown top-level keys not held by the Song model are
  preserved across the track-version round trip, except `playlistTrackVersions`.
- The crate is a standalone workspace member (`[workspace]` in its Cargo.toml);
  remove that table when it joins the root workspace `members`.
