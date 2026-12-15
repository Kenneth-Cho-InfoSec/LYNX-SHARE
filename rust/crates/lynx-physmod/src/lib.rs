//! Port of the LYNX SHARE physical-modelling sources (`src/core/physmod`).
//! See `PORTING.md`.
//!
//! `lynx_model` is the LYNX Model engine and its table/interpolation layer; the
//! modal core (`ModalBank`) lives in `lynx-dsp` and is reused from there. The
//! instrument wrapper and the bank / catalog / preset plumbing are here too.

pub mod banks;
pub mod catalog;
pub mod editor;
pub mod fl_preset;
pub mod genpresets;
pub mod instrument;
pub mod lynx_model;
pub mod model_params;
pub mod natives;
pub mod tables;
