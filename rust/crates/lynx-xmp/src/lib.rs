//! Port of libxmp-lite (third_party/libxmp-lite) for tracker rendering.
//!
//! The public surface mirrors the C functions used by `tools/modrender.cpp`:
//! create a context, load a module, start the player, play one tick at a time,
//! read the frame info, seek, and set the mixer parameters.

pub mod loaders;
pub mod mixer;
pub mod module;
pub mod period;
pub mod player;

use mixer::Interp;
pub use module::{Format, Module};
use player::Player;

pub const XMP_END: i32 = 1;
pub const XMP_ERROR_INTERNAL: i32 = 2;
pub const XMP_ERROR_FORMAT: i32 = 3;
pub const XMP_ERROR_LOAD: i32 = 4;
pub const XMP_ERROR_SYSTEM: i32 = 6;
pub const XMP_ERROR_INVALID: i32 = 7;
pub const XMP_ERROR_STATE: i32 = 8;

pub const XMP_PLAYER_AMP: i32 = 0;
pub const XMP_PLAYER_MIX: i32 = 1;
pub const XMP_PLAYER_INTERP: i32 = 2;
pub const XMP_PLAYER_VOLUME: i32 = 7;

pub const XMP_INTERP_NEAREST: i32 = 0;
pub const XMP_INTERP_LINEAR: i32 = 1;
pub const XMP_INTERP_SPLINE: i32 = 2;

pub const XMP_MIN_SRATE: i32 = 4000;
pub const XMP_MAX_SRATE: i32 = 768000;

/// The module format read from a buffer, without loading it.
pub fn format_of(bytes: &[u8]) -> Option<Format> {
    if loaders::xm::test(bytes) {
        Some(Format::Xm)
    } else if loaders::it::test(bytes) {
        Some(Format::It)
    } else if loaders::s3m::test(bytes) {
        Some(Format::S3m)
    } else if loaders::test(bytes) {
        Some(Format::Mod)
    } else {
        None
    }
}

/// Loads a module from memory. `None` for an unsupported or malformed file.
pub fn load_module_from_memory(bytes: &[u8]) -> Option<Module> {
    if loaders::xm::test(bytes) {
        loaders::xm::load(bytes)
    } else if loaders::it::test(bytes) {
        loaders::it::load(bytes)
    } else if loaders::s3m::test(bytes) {
        loaders::s3m::load(bytes)
    } else if loaders::test(bytes) {
        loaders::load(bytes)
    } else {
        None
    }
}

/// An xmp context (the C `xmp_context`).
#[derive(Default)]
pub struct Context {
    module: Option<Module>,
    player: Option<Player>,
    rate: i32,
    interp: Interp,
    mix: i32,
}

impl Context {
    pub fn create() -> Self {
        Self { module: None, player: None, rate: 44100, interp: Interp::Linear, mix: 100 }
    }

    pub fn load_module(&mut self, path: &str) -> Result<(), i32> {
        let bytes = std::fs::read(path).map_err(|_| XMP_ERROR_LOAD)?;
        self.load_module_from_memory(&bytes)
    }

    pub fn load_module_from_memory(&mut self, bytes: &[u8]) -> Result<(), i32> {
        let m = load_module_from_memory(bytes).ok_or(XMP_ERROR_FORMAT)?;
        self.module = Some(m);
        self.player = None;
        Ok(())
    }

    pub fn start_player(&mut self, rate: i32, _flags: i32) -> Result<(), i32> {
        if !(XMP_MIN_SRATE..=XMP_MAX_SRATE).contains(&rate) {
            return Err(XMP_ERROR_INVALID);
        }
        let m = self.module.clone().ok_or(XMP_ERROR_STATE)?;
        self.rate = rate;
        self.player = Some(Player::new(m, rate, self.interp, self.mix));
        Ok(())
    }

    pub fn play_frame(&mut self) -> i32 {
        match &mut self.player {
            Some(p) => p.play_frame(),
            None => XMP_ERROR_STATE,
        }
    }

    pub fn get_frame_info(&self) -> Option<player::FrameInfo> {
        self.player.as_ref().map(|p| p.frame_info())
    }

    pub fn seek(&mut self, pos: i32) {
        if let Some(p) = &mut self.player {
            p.seek(pos.max(0) as usize);
        }
    }

    pub fn set_player(&mut self, param: i32, value: i32) -> i32 {
        match param {
            XMP_PLAYER_MIX => {
                self.mix = value.clamp(0, 100);
                if let Some(p) = &mut self.player {
                    p.mix = self.mix;
                }
                0
            }
            XMP_PLAYER_INTERP => {
                self.interp = match value {
                    XMP_INTERP_NEAREST => Interp::Nearest,
                    XMP_INTERP_SPLINE => Interp::Spline,
                    _ => Interp::Linear,
                };
                if let Some(p) = &mut self.player {
                    p.interp = self.interp;
                }
                0
            }
            _ => XMP_ERROR_INVALID,
        }
    }

    pub fn end_player(&mut self) {
        self.player = None;
    }

    pub fn release_module(&mut self) {
        self.player = None;
        self.module = None;
    }

    pub fn free(self) {}
}

impl Drop for Context {
    fn drop(&mut self) {}
}
