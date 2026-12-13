//! Re-export: the canonical port lives in `lynx-core-j` (`src/core/VideoPlayer.{h,cpp}`).
//! `td` and `TempoMap` here keep this crate's earlier draft paths working.

pub use lynx_core_j::tempo_map::TempoMap;
pub use lynx_core_j::video_player::*;

/// FL's time display modes under this crate's earlier draft names.
pub mod td {
    #![allow(non_upper_case_globals)]
    pub const hms: i32 = super::time_display::HMS;
    pub const smpte23976: i32 = super::time_display::SMPTE23976;
    pub const smpte24: i32 = super::time_display::SMPTE24;
    pub const smpte25: i32 = super::time_display::SMPTE25;
    pub const smpte2997drop: i32 = super::time_display::SMPTE2997DROP;
    pub const smpte30: i32 = super::time_display::SMPTE30;
    pub const smpteAuto: i32 = super::time_display::SMPTEAUTO;
    pub const smpte2997: i32 = super::time_display::SMPTE2997;
    pub const smpte48: i32 = super::time_display::SMPTE48;
    pub const smpte50: i32 = super::time_display::SMPTE50;
    pub const smpte5994drop: i32 = super::time_display::SMPTE5994DROP;
    pub const smpte5994: i32 = super::time_display::SMPTE5994;
    pub const smpte60: i32 = super::time_display::SMPTE60;
    pub const smpte72: i32 = super::time_display::SMPTE72;
    pub const smpte120: i32 = super::time_display::SMPTE120;
}
