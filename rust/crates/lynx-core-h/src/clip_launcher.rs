//! The clip grid's slot model that `MidiDrop` needs. Port of the `setClip` path of
//! `core/ClipLauncher.{h,cpp}` (`maxTracks`, `maxScenes`, `ensureGrid`, `freeSlot`, `clearClip`,
//! `setClip`).
//!
//! The full launcher (follow actions, launch quantisation, the live player) is ported in
//! `lynx-engine/src/clip_launcher.rs`; this crate only depends on `lynx-core`.

use lynx_core::song::project::{ClipGrid, ClipGridScene, ClipGridSlot};
use lynx_core::song::{Clip, ClipKind, Song};

pub const MAX_TRACKS: i32 = 500; // the Playlist's tracks
pub const MAX_SCENES: i32 = 1000;
pub const MAX_SLOTS: i32 = 32000; // Clip::gridSlot is 16 bits

// The song's grid, created when it has none (with one scene).
pub fn ensure_grid(song: &mut Song) -> &mut ClipGrid {
    if song.clip_grid.is_none() {
        let mut grid = ClipGrid::default();
        grid.scenes.push(ClipGridScene::default());
        song.clip_grid = Some(grid);
    }
    song.clip_grid.as_mut().unwrap()
}

fn clip_index_at(grid: &ClipGrid, track: i32, scene: i32) -> Option<usize> {
    for (i, c) in grid.clips.iter().enumerate() {
        if c.track == track
            && c.length > 0
            && c.grid_slot >= 0
            && (c.grid_slot as usize) < grid.slots.len()
            && grid.slots[c.grid_slot as usize].scene == scene
        {
            return Some(i);
        }
    }
    None
}

// A slot id no clip refers to, or a new one (-1 at the limit).
fn free_slot(grid: &mut ClipGrid) -> i32 {
    let mut used = vec![false; grid.slots.len()];
    for c in &grid.clips {
        if c.grid_slot >= 0 && (c.grid_slot as usize) < used.len() {
            used[c.grid_slot as usize] = true;
        }
    }
    if let Some(i) = used.iter().position(|u| !u) {
        return i as i32;
    }
    if grid.slots.len() as i32 >= MAX_SLOTS {
        return -1;
    }
    grid.slots.push(ClipGridSlot::default());
    grid.slots.len() as i32 - 1
}

pub fn clear_clip(song: &mut Song, track: i32, scene: i32) -> bool {
    let Some(grid) = song.clip_grid.as_mut() else { return false };
    let Some(i) = clip_index_at(grid, track, scene) else { return false };
    grid.clips.remove(i);
    true
}

// The clip in (track, scene), or None.
pub fn clip_at(grid: &ClipGrid, track: i32, scene: i32) -> Option<&Clip> {
    clip_index_at(grid, track, scene).map(|i| &grid.clips[i])
}

// Puts a clip in a slot, replacing what is there; returns the slot's id, -1 when it cannot be placed.
pub fn set_clip(song: &mut Song, track: i32, scene: i32, mut clip: Clip) -> i32 {
    if !(0..MAX_TRACKS).contains(&track)
        || !(0..MAX_SCENES).contains(&scene)
        || clip.length <= 0
        || (clip.kind != ClipKind::Pattern && clip.kind != ClipKind::Audio)
    {
        return -1;
    }
    ensure_grid(song);
    clear_clip(song, track, scene);
    let grid = song.clip_grid.as_mut().unwrap();
    let id = free_slot(grid);
    if id < 0 {
        return -1;
    }
    while grid.scenes.len() <= scene as usize {
        grid.scenes.push(ClipGridScene::default());
    }
    grid.slots[id as usize] = ClipGridSlot::default();
    grid.slots[id as usize].scene = scene;
    // a Playlist clip's groove goes with it: on the grid a clip's groove is its slot's
    if clip.kind == ClipKind::Pattern {
        grid.slots[id as usize].groove = clip.groove;
    }
    clip.groove = 0;
    clip.track = track;
    clip.start = 0;
    clip.crossfade_in = 0;
    clip.crossfade_out = 0;
    clip.grid_slot = id as i16;
    grid.clips.push(clip);
    id
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn set_clip_validates_and_replaces_slots() {
        let mut song = Song::default();
        let mut pat = Clip::default();
        pat.kind = ClipKind::Pattern;
        pat.length = 480;
        pat.groove = 7;

        assert_eq!(set_clip(&mut song, -1, 0, pat.clone()), -1);
        assert_eq!(set_clip(&mut song, 0, MAX_SCENES, pat.clone()), -1);
        let mut empty = pat.clone();
        empty.length = 0;
        assert_eq!(set_clip(&mut song, 0, 0, empty), -1);
        let mut auto = pat.clone();
        auto.kind = ClipKind::Automation;
        assert_eq!(set_clip(&mut song, 0, 0, auto), -1);

        let slot0 = set_clip(&mut song, 2, 3, pat);
        assert_eq!(slot0, 0);
        let grid = song.clip_grid.as_ref().unwrap();
        assert_eq!(grid.scenes.len(), 4);
        assert_eq!(grid.slots[0].scene, 3);
        assert_eq!(grid.slots[0].groove, 7);
        let placed = clip_at(grid, 2, 3).unwrap();
        assert_eq!(placed.track, 2);
        assert_eq!(placed.groove, 0);

        let mut audio = Clip::default();
        audio.kind = ClipKind::Audio;
        audio.length = 960;
        let slot_reused = set_clip(&mut song, 2, 3, audio);
        assert_eq!(slot_reused, 0);
        assert_eq!(song.clip_grid.as_ref().unwrap().slots[0].groove, 0);
        assert!(clear_clip(&mut song, 2, 3));
        assert!(!clear_clip(&mut song, 2, 3));
        assert!(clip_at(song.clip_grid.as_ref().unwrap(), 2, 3).is_none());
    }
}
