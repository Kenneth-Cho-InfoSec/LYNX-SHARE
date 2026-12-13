//! Sample interfaces of `src/core/Instruments.h`: `SampleData` (an already
//! decoded sample), `LoadedZone` and the Sampler's gain law.
//!
//! `lynx-core` already has `SampleZone`; it is used for a loaded zone. The C++
//! keeps long samples in a memory-mapped cache through raw pointers; here the
//! mapping is an `Arc<[f32]>` (the owner of the mapping), so the views are safe.

use std::sync::Arc;

use lynx_core::song::SampleZone;

/// One cue point / region of a WAV (`SampleData::FileMarker`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FileMarker {
    pub start: i64,
    pub end: i64,
    pub name: String,
}

impl FileMarker {
    pub fn is_region(&self) -> bool {
        self.end > self.start
    }
}

/// Audio of an already-decoded sample (loaded off the audio thread).
#[derive(Clone, Debug)]
pub struct SampleData {
    pub left: Vec<f32>,
    pub right: Vec<f32>, // empty = mono
    pub sample_rate: f64,
    /// the file's own loop (WAV smpl chunk, first loop): frames [loop_start, loop_end), -1 = none
    pub loop_start: i64,
    pub loop_end: i64,
    /// a WAV's cue points / regions (their starts, ascending)
    pub marker_starts: Vec<i64>,
    /// the same cue points with their labels and region ends, sorted by start
    pub file_markers: Vec<FileMarker>,
    /// ACID beat count (0 = none)
    pub acid_beats: f32,
    /// the file's slice markers (`strc` entries after the first; 0 = none)
    pub slice_markers: i32,
    pub bits_per_sample: i32,
    pub float_data: bool,
    /// a sample FL's precomputed effects were applied to: it holds only the played region
    pub cropped: bool,
    pub crop_from: f64,
    pub crop_to: f64,
    /// the mapped cache (the owner is the Arc itself); None = the vectors above hold it
    pub mapped_left: Option<Arc<[f32]>>,
    pub mapped_right: Option<Arc<[f32]>>,
}

impl Default for SampleData {
    fn default() -> Self {
        Self {
            left: Vec::new(),
            right: Vec::new(),
            sample_rate: 44100.0,
            loop_start: -1,
            loop_end: -1,
            marker_starts: Vec::new(),
            file_markers: Vec::new(),
            acid_beats: 0.0,
            slice_markers: 0,
            bits_per_sample: 0,
            float_data: false,
            cropped: false,
            crop_from: 0.0,
            crop_to: 1.0,
            mapped_left: None,
            mapped_right: None,
        }
    }
}

impl SampleData {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_mapped(&self) -> bool {
        self.mapped_left.is_some()
    }

    pub fn frames(&self) -> usize {
        if self.is_mapped() {
            self.mapped_left.as_ref().map_or(0, |m| m.len())
        } else {
            self.left.len()
        }
    }

    pub fn left_data(&self) -> &[f32] {
        match &self.mapped_left {
            Some(m) => m,
            None => &self.left,
        }
    }

    pub fn right_data(&self) -> &[f32] {
        if self.is_mapped() {
            match &self.mapped_right {
                Some(m) => m,
                None => self.mapped_left.as_ref().map_or(&[], |m| m),
            }
        } else if self.right.is_empty() {
            &self.left
        } else {
            &self.right
        }
    }

    pub fn is_stereo(&self) -> bool {
        if self.is_mapped() { self.mapped_right.is_some() } else { !self.right.is_empty() }
    }
}

/// Multi-sample sampler: a zone with its sample already loaded (None = missing file).
#[derive(Clone, Debug, Default)]
pub struct LoadedZone {
    pub zone: SampleZone,
    pub sample: Option<Arc<SampleData>>,
}

/// The Sampler's Gain knob (`SamplerSettings::gain_db`) as a factor: clamped to
/// -24..+24 dB, exactly 1 at 0 dB (and for NaN).
pub fn sampler_gain(db: f32) -> f32 {
    if !db.is_finite() || db == 0.0 {
        return 1.0;
    }
    10.0f64.powf(db.clamp(-24.0, 24.0) as f64 / 20.0) as f32
}
