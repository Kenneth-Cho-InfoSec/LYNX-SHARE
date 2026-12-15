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
pub use module::{Format, Module, MAX_CHANNELS};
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
/// Output format flag for `start_player` (xmp.h): mix to mono instead of stereo.
pub const XMP_FORMAT_MONO: i32 = 1 << 2;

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
    master_vol: i32,
}

impl Context {
    pub fn create() -> Self {
        Self { module: None, player: None, rate: 44100, interp: Interp::Linear, mix: 100, master_vol: 100 }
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

    pub fn start_player(&mut self, rate: i32, flags: i32) -> Result<(), i32> {
        if !(XMP_MIN_SRATE..=XMP_MAX_SRATE).contains(&rate) {
            return Err(XMP_ERROR_INVALID);
        }
        let m = self.module.clone().ok_or(XMP_ERROR_STATE)?;
        self.rate = rate;
        let mut p = Player::new(m, rate, self.interp, self.mix);
        p.mono = flags & XMP_FORMAT_MONO != 0;
        p.master_vol = self.master_vol;
        self.player = Some(p);
        Ok(())
    }

    pub fn play_frame(&mut self) -> i32 {
        match &mut self.player {
            Some(p) => p.play_frame(),
            None => XMP_ERROR_STATE,
        }
    }

    /// C `xmp_channel_vol` (control.c): per-channel volume 0..100, default
    /// 100 at every start. Returns the previous value; an out-of-range `vol`
    /// leaves it unchanged (so vol=-1 queries). Error codes follow this
    /// crate's positive convention.
    pub fn channel_vol(&mut self, chn: i32, vol: i32) -> i32 {
        let Some(p) = &mut self.player else {
            return XMP_ERROR_STATE;
        };
        if !(0..MAX_CHANNELS as i32).contains(&chn) {
            return XMP_ERROR_INVALID;
        }
        let prev = p.channel_vol[chn as usize];
        if (0..=100).contains(&vol) {
            p.channel_vol[chn as usize] = vol;
        }
        prev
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
        // C xmp_set_player (control.c): these parameters require the playing
        // state; out-of-range values are rejected, never clamped.
        if self.player.is_none() {
            return XMP_ERROR_STATE;
        }
        match param {
            XMP_PLAYER_AMP => {
                if !(0..=3).contains(&value) {
                    return XMP_ERROR_INVALID;
                }
                if let Some(p) = &mut self.player {
                    p.amp = value;
                }
                0
            }
            XMP_PLAYER_MIX => {
                if !(-100..=100).contains(&value) {
                    return XMP_ERROR_INVALID;
                }
                self.mix = value;
                if let Some(p) = &mut self.player {
                    p.mix = self.mix;
                }
                0
            }
            XMP_PLAYER_VOLUME => {
                if !(0..=200).contains(&value) {
                    return XMP_ERROR_INVALID;
                }
                self.master_vol = value;
                if let Some(p) = &mut self.player {
                    p.master_vol = self.master_vol;
                }
                0
            }
            XMP_PLAYER_INTERP => {
                self.interp = match value {
                    XMP_INTERP_NEAREST => Interp::Nearest,
                    XMP_INTERP_LINEAR => Interp::Linear,
                    XMP_INTERP_SPLINE => Interp::Spline,
                    _ => return XMP_ERROR_INVALID,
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
