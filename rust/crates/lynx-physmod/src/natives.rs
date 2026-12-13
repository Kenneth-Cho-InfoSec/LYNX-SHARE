//! The LYNX Model part of `src/core/NativeEngines.{h,cpp}`: a new channel of
//! the generator, and the host's file access it would use for FL's presets.

use lynx_core::song::{ChannelDef, InstrumentKind};

use crate::banks;
use crate::catalog;

/// The host's preset files (`lynx::natives::FlAccess`).
pub trait FlAccess {
    fn file_exists(&self, path: &str) -> bool;
    fn read_file(&self, path: &str) -> Vec<u8>;
    fn list_presets(&self, folder: &str) -> Vec<String>;
}

/// No FL Studio installed.
pub struct NoFl;

impl FlAccess for NoFl {
    fn file_exists(&self, _path: &str) -> bool {
        false
    }
    fn read_file(&self, _path: &str) -> Vec<u8> {
        Vec::new()
    }
    fn list_presets(&self, _folder: &str) -> Vec<String> {
        Vec::new()
    }
}

/// `lynx::natives::makeChannel`: a new channel of `kind`. LYNX Model starts from
/// the first preset of LYNX's own bank; FL's user default preset is imported by
/// [`channel_from_preset_file`] when a caller has one.
pub fn make_channel(kind: InstrumentKind, fl: &dyn FlAccess) -> Option<ChannelDef> {
    let engine = catalog::instrument_engine(kind)?;
    let _ = (fl, engine.preset_folder);
    banks::default_channel(kind, engine.name)
}

/// `lynx::natives::channelFromPresetFile`: a channel from an FL `.fst` preset.
pub fn channel_from_preset_file(kind: InstrumentKind, path: &str, fl: &dyn FlAccess) -> Option<ChannelDef> {
    if !fl.file_exists(path) {
        return None;
    }
    let bytes = fl.read_file(path);
    let mut def = crate::fl_preset::channel_from_fst(&bytes)?;
    if def.instrument != kind {
        return None;
    }
    def.name = catalog::instrument_engine(kind)?.name.to_owned();
    def.mixer_track = 0;
    Some(def)
}
