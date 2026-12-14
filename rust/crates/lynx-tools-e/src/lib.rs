//! Developer and benchmark tools. Each binary ports the C++ tool of the same name from `tools/`, and the
//! shared measurement helpers live in [`bench`]. See `../PORTING.md` and `PORTING.md`.

pub mod bankaudit;
pub mod bench;
pub mod effect_registry;
pub mod fxrender;
