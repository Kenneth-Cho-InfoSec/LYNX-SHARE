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
  are dropped via `lynx_core::song::trackversions::keep_active_only`
  (`trackversions::keepActiveOnly` with `takecleanup::automationUses` local
  there) before the step chain runs. A former local copy counted the current
  arrangement's clips (the C++ `forEachClipList` skips it: the Playlist's are
  its clips) and spared live-link curves (the C++ spares none in
  `keepActiveOnly`); delegating to the core port removes both drifts.
- Ogun/Autogun link-velocity probe (`ogun_links_velocity`): full
  `parseState` validation (known-mismatch hashes, pre-14 image, comment
  forms, Autogun seed, all 13 articulators and 4 maps via curve-version
  point sizes); a corrupt curve now suppresses the loss line, as in C++.
- Harmor resynthesis probe (`harmor_uses_resynthesis`): current-layout states
  (version >= 16) are walked in full, and old-layout states (11..15) go
  through a port of `upgradeOldState` (385 params with the articulator-33
  smoothing inserted, version-11 smoothing-time conversion, articulator 33's
  defaults inserted, global block + empty preset text) before the same walk.

Tests: 57 (`cargo test -p lynx-downgrade`), including the 0.1.31 step's
`slotsFor0131` (10-slot cut, row squeeze, automation detach) and
`noteRepeatsFor0131` (ratchet strikes, velocity bend, clamp, Condition/cycle,
strike order), the 0.1.30 step's `keyMarkersFor0130` and `jsfxFor0130`
(insert Utility + detach, channel Sampler, nested Patcher, untouched non-JSFX),
the 0.1.28 rollup's note MPE/Repeat cut, Pattern Block mute removal, clip
pitch clamp, clip-slot marker/scale drops, DirectWave short zone records and
Newtone v3 -> v2 state rewrite, `toRelease0128`'s PDC line, tempo markers and
side-chain line, `toRelease0131`'s Pitch/3x Osc automation lines, engineRev
caps, controller links and Effector law rewrites, and `toRelease0127`'s
channel fields, clip groove/envelopes and automation links, the 0.1.28
rollup's effect-revision/hidden-law cuts (Voice Shift, Ridge, Hush, Echoform,
Lattice, LuxeVerb, the four verbs, Facet EQ, Crest, Peak shapes), its warp
engines and Tetra/Helix/Braid/Live-import flattening, the 0.1.31 rev-5 slide
lines and Peak/Envelope controller first-value line, and the 0.1.30 step's
LYNX Model, Effector part-2 laws >= 41, Gross Beat scratch cut, Helix ext4
cut + revision rollback, export skip markers, slide-note-properties counts,
main volume, SimSynth and tracker lines.
The Pattern Block test found and fixed an out-of-bounds on an emptied block
list.

## Notes

- JSON uses `lynx_platform::theme_settings::{parse, write}` (same JSON shape as
  the project document). Unknown top-level keys not held by the Song model are
  preserved across the track-version round trip, except `playlistTrackVersions`.
- The crate is a standalone workspace member (`[workspace]` in its Cargo.toml);
  remove that table when it joins the root workspace `members`.
