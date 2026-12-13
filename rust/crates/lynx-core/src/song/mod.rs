//! Song data model: the value types and the Song itself. Port of `src/core/Song.h`
//! (the model is split over submodules by concern).

pub mod automation;
pub mod autopoints;
pub mod arrangeops;
pub mod channel;
pub mod chordlane;
pub mod clip;
pub mod fade_defaults;
pub mod marker;
pub mod markerplan;
pub mod meter;
pub mod links;
pub mod mixer;
pub mod mixerops;
pub mod note;
pub mod noteedit;
pub mod pattern;
pub mod patternblocks;
pub mod pdc;
pub mod playlist;
pub mod project;
pub mod samplerparam;
pub mod sections;
pub mod session_ids;
pub mod song;
pub mod songbytes;
pub mod songfade;
pub mod songstats;
pub mod songwrap;
pub mod synthparams;
pub mod voltage;
pub mod values;
pub mod video;
pub mod tempomap;

pub use automation::*;
pub use channel::*;
pub use clip::*;
pub use marker::*;
pub use meter::*;
pub use mixer::*;
pub use note::*;
pub use playlist::*;
pub use song::*;
pub use values::*;
pub use video::{VideoClip, VideoSettings, VideoTrack};
