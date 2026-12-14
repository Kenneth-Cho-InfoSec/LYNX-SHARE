//! Port of the LYNX SHARE C++ UI sources owned by this crate. See `PORTING.md`.
//!
//! The `Mixer*` files of `src/ui`: `MixerComponent.h`'s pure logic and `MixerBasicsCheck.h`'s laws, plus the
//! `EffectsPanel` model that header declares. `MixerComponent.cpp` is ported in `lynx-ui-b` and `MixerRowsView` in
//! `lynx-platform`.

pub mod effects_panel;
pub mod geom;
pub mod loudness;
pub mod mixer_basics_check;
pub mod mixer_component;
pub mod mixer_helpers;
pub mod slot_copy;
pub mod slot_drag;
pub mod slot_watch;
pub mod strip;
