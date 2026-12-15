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
- Ogun/Autogun link-velocity probe (`ogun_links_velocity`): full
  `parseState` validation (known-mismatch hashes, pre-14 image, comment
  forms, Autogun seed, all 13 articulators and 4 maps via curve-version
  point sizes); a corrupt curve now suppresses the loss line, as in C++.
- Harmor resynthesis probe (`harmor_uses_resynthesis`): current-layout states
  (version >= 16) are walked in full, and old-layout states (11..15) go
  through a port of `upgradeOldState` (385 params with the articulator-33
  smoothing inserted, version-11 smoothing-time conversion, articulator 33's
  defaults inserted, global block + empty preset text) before the same walk.

## Notes

- JSON uses `lynx_platform::theme_settings::{parse, write}` (same JSON shape as
  the project document). Unknown top-level keys not held by the Song model are
  preserved across the track-version round trip, except `playlistTrackVersions`.
- The crate is a standalone workspace member (`[workspace]` in its Cargo.toml);
  remove that table when it joins the root workspace `members`.
