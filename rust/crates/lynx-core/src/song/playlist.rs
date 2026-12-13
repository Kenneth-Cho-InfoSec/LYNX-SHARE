//! Playlist track values of the Song model. Port of the `TrackVersion` / `PlaylistTrack` block of
//! `Song.h`.

use super::clip::Clip;
use super::links::{AutomationLane, PlaylistTrackMode, TrackPerformance};
use super::mixer::EffectSlot;

// A named alternate version of a whole Playlist track.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TrackVersion {
    pub name: String,
    pub clips: Vec<Clip>,
    pub lanes: Vec<AutomationLane>,
    pub has_chain: bool,
    pub chain: Vec<EffectSlot>,
}

// Header of a Playlist track.
#[derive(Clone, Debug, PartialEq)]
pub struct PlaylistTrack {
    pub name: String,
    pub muted: bool,
    pub height: i32,
    pub colour: u32,
    pub grouped: bool,
    pub collapsed: bool,
    pub nest: i32,
    pub comp_track: bool,
    pub take_lane: bool,
    pub mode: PlaylistTrackMode,
    pub mixer_track: i32,
    pub channel: i32,
    pub performance: TrackPerformance,
    pub locked_to_content: bool,
    pub locked_height: i32,
    pub icon: i32,
    pub lanes: Vec<AutomationLane>,
    pub lanes_folded: bool,
    pub folded: bool,
    pub solo_lock: bool,
    pub own_clips: bool,
    pub hidden: bool,
    pub pinned: bool,
    pub versions: Vec<TrackVersion>,
    pub active_version: i32,
    pub version_arrangement: i32,
    pub notes: String,
}

impl Default for PlaylistTrack {
    fn default() -> Self {
        Self {
            name: String::new(),
            muted: false,
            height: 0,
            colour: 0,
            grouped: false,
            collapsed: false,
            nest: 0,
            comp_track: false,
            take_lane: false,
            mode: PlaylistTrackMode::Unassigned,
            mixer_track: -1,
            channel: -1,
            performance: TrackPerformance::default(),
            locked_to_content: false,
            locked_height: -1,
            icon: 0,
            lanes: Vec::new(),
            lanes_folded: false,
            folded: false,
            solo_lock: false,
            own_clips: false,
            hidden: false,
            pinned: false,
            versions: Vec::new(),
            active_version: 0,
            version_arrangement: 0,
            notes: String::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn playlist_track_defaults() {
        let t = PlaylistTrack::default();
        assert_eq!(t.mode, PlaylistTrackMode::Unassigned);
        assert_eq!(t.mixer_track, -1);
        assert_eq!(t.channel, -1);
        assert_eq!(t.locked_height, -1);
        assert!(t.versions.is_empty());
        assert_eq!(t.active_version, 0);
    }

    #[test]
    fn track_version_defaults() {
        let v = TrackVersion::default();
        assert!(!v.has_chain);
        assert!(v.clips.is_empty());
        assert!(v.chain.is_empty());
    }
}
