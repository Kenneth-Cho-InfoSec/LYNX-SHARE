//! Port of the non-drawing decisions of `src/ui/MixerComponent.cpp`: the strip selection, the strip layout (docks,
//! hidden inserts, separators, the Master, the "+" button) and the mute / solo switches. The JUCE strips and painting
//! stay the host. The layout widths come from `lynx-platform`'s `mixer_layout` and `mixer_rows_view`.

use std::collections::BTreeSet;

use lynx_core::song::mixer::MixerDock;
use lynx_core::song::Song;
use lynx_platform::mixer_layout::{self, Layout, Spec};

use super::mixer_ops;

pub const HIDDEN_X: i32 = -100_000;
pub const DOCK_GAP: i32 = 18;
pub const SEPARATOR_GAP: i32 = 14;
pub const DEFAULT_STRIP_HEIGHT: i32 = 300;
pub const CURRENT_STRIP: i32 = -1;

#[derive(Clone, Debug)]
pub struct MixerState {
    pub layout: Layout,
    pub selection: Vec<i32>,
    pub selected: i32,
    /// Unused inserts shown anyway (added with "+", selected, or receiving audio).
    pub revealed: BTreeSet<i32>,
    pub show_used_only: bool,
    pub visible_height: i32,
    /// Layout x of every track (and the "+" button at `mixer.size()`), before pinning.
    pub strip_xs: Vec<i32>,
    /// Per track: not shown (unused, "Show only used inserts").
    pub hidden: Vec<bool>,
    pub content_width: i32,
    pub dock_block_start: [i32; 3],
    pub dock_block_end: [i32; 3],
    pub dock_gaps: Vec<i32>,
    pub separator_lines: Vec<i32>,
    /// The armed inserts (the engine's set; the strip's arm button).
    pub armed: BTreeSet<i32>,
}

impl Default for MixerState {
    fn default() -> Self {
        Self {
            layout: mixer_layout::DEFAULT_LAYOUT,
            selection: vec![0],
            selected: 0,
            revealed: BTreeSet::new(),
            show_used_only: false,
            visible_height: DEFAULT_STRIP_HEIGHT,
            strip_xs: Vec::new(),
            hidden: Vec::new(),
            content_width: 0,
            dock_block_start: [0; 3],
            dock_block_end: [0; 3],
            dock_gaps: Vec::new(),
            separator_lines: Vec::new(),
            armed: BTreeSet::new(),
        }
    }
}

impl MixerState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn spec(&self) -> Spec {
        mixer_layout::spec_of(self.layout)
    }

    pub fn set_layout(&mut self, layout: Layout) {
        self.layout = layout;
    }

    pub fn set_visible_height(&mut self, height: i32) {
        self.visible_height = height.max(DEFAULT_STRIP_HEIGHT);
    }

    pub fn is_hidden(&self, track: i32) -> bool {
        track > 0 && (track as usize) < self.hidden.len() && self.hidden[track as usize]
    }

    pub fn strip_width_of(&self, track: i32) -> i32 {
        if track == 0 { self.spec().master_width } else { self.spec().strip_width }
    }

    /// The strips left to right in their docks; hidden inserts take no room.
    pub fn layout_strips(&mut self, song: &Song) {
        let tracks = song.mixer.size() as i32;
        self.strip_xs = vec![0; tracks as usize + 1];
        self.hidden = vec![false; tracks as usize + 1];
        if self.show_used_only {
            self.revealed.insert(self.selected);
            self.revealed.extend(self.selection.iter().copied());
            self.hidden = mixer_ops::hidden_unused_inserts(song, &self.revealed);
        }
        if let Some(c) = Some(mixer_ops::current_track(song)).filter(|&c| c > 0) {
            self.hidden[c as usize] = true;
        }
        self.dock_gaps.clear();
        self.separator_lines.clear();
        let mut x = 4;
        let mut any = false;
        let mut after_master = false;
        for dock in [MixerDock::Left, MixerDock::Middle, MixerDock::Right] {
            let d = match dock {
                MixerDock::Left => 0,
                MixerDock::Middle => 1,
                MixerDock::Right => 2,
            };
            self.dock_block_start[d] = x;
            let mut first = true;
            for t in 0..tracks {
                let track = &song.mixer[t as usize];
                if track.dock != dock {
                    continue;
                }
                if self.hidden[t as usize] {
                    self.strip_xs[t as usize] = HIDDEN_X;
                    continue;
                }
                if any && first && dock == MixerDock::Right {
                    self.dock_gaps.push(x + DOCK_GAP / 2 - 2);
                    x += DOCK_GAP;
                } else if !first && track.separator && t > 0 {
                    self.separator_lines.push(x + SEPARATOR_GAP / 2 - 3);
                    x += SEPARATOR_GAP;
                } else if after_master {
                    x += 8;
                }
                self.strip_xs[t as usize] = x;
                x += self.strip_width_of(t);
                any = true;
                first = false;
                after_master = t == 0;
            }
            if dock == MixerDock::Middle {
                if after_master {
                    x += 8;
                }
                self.strip_xs[tracks as usize] = x;
                x += self.spec().strip_width;
                after_master = false;
                any = true;
            }
            self.dock_block_end[d] = x;
            if dock == MixerDock::Left && !first {
                self.dock_gaps.push(x + DOCK_GAP / 2 - 2);
                x += DOCK_GAP;
                self.dock_block_end[d] = x;
                after_master = false;
            }
        }
        self.content_width = x + 8;
    }

    pub fn dock_of(&self, song: &Song, track: i32) -> MixerDock {
        if track >= 0 && (track as usize) < song.mixer.size() {
            song.mixer[track as usize].dock
        } else {
            MixerDock::Middle
        }
    }

    /// How far a pinned dock is scrolled (the left block sticks to the left edge, the right one to the right).
    pub fn pin_offset(&self, song: &Song, dock: MixerDock, scroll: i32, visible: i32) -> i32 {
        let scroll = scroll.max(0);
        let d = match dock {
            MixerDock::Left => 0,
            MixerDock::Middle => return 0,
            MixerDock::Right => 2,
        };
        let _ = song;
        if dock == MixerDock::Left {
            if self.dock_block_end[d] > self.dock_block_start[d] {
                return scroll.min((self.content_width - self.dock_block_end[d]).max(0));
            }
            0
        } else if self.dock_block_end[d] > self.dock_block_start[d] {
            0.min(scroll + visible - self.content_width)
        } else {
            0
        }
    }

    pub fn strip_x(&self, song: &Song, track: i32, scroll: i32, visible: i32) -> i32 {
        if track >= 0 && (track as usize) < self.strip_xs.len() {
            return self.strip_xs[track as usize] + self.pin_offset(song, self.dock_of(song, track), scroll, visible);
        }
        if track == 0 {
            return 4;
        }
        4 + self.spec().master_width + 8 + (track - 1) * self.spec().strip_width
    }

    /// FL's Current track (0 = Master) at `track`, which never hides.
    pub fn keep_selection_shown(&mut self, song: &Song) {
        if !self.show_used_only {
            return;
        }
        let was_hidden = self.selection.iter().any(|&t| !self.revealed.contains(&t) && self.is_hidden(t))
            || (!self.revealed.contains(&self.selected) && self.is_hidden(self.selected));
        if was_hidden {
            self.layout_strips(song);
        }
    }

    pub fn select_track(&mut self, song: &Song, track: i32) {
        let count = song.mixer.size() as i32;
        self.selected = track.clamp(0, (count - 1).max(0));
        self.selection = vec![self.selected];
        self.keep_selection_shown(song);
    }

    pub fn neighbour_of(&self, song: &Song, delta: i32) -> i32 {
        let count = song.mixer.size() as i32;
        mixer_ops::neighbour_track(count, self.selected, delta, |t| self.show_used_only && !self.revealed.contains(&t) && self.is_hidden(t))
    }

    /// The exact rule of the C++ `setSelection`: valid rows only, the primary always in, sorted and unique.
    pub fn set_selection(&mut self, song: &Song, mut tracks: Vec<i32>, primary: i32) {
        let count = song.mixer.size() as i32;
        tracks.retain(|&t| t >= 0 && t < count);
        let primary = primary.clamp(0, (count - 1).max(0));
        tracks.push(primary);
        tracks.sort_unstable();
        tracks.dedup();
        self.selection = tracks;
        self.selected = primary;
        self.keep_selection_shown(song);
    }

    /// Alt+Left / Right: moves the selected inserts as a block.
    pub fn move_selected(&mut self, song: &mut Song, delta: i32) -> bool {
        let mut moved = self.selection.clone();
        let ok = mixer_ops::move_tracks(song, &mut moved, delta);
        if ok {
            let count = song.mixer.size() as i32;
            let primary = (self.selected + if delta < 0 { -1 } else { 1 }).clamp(1, (count - 1).max(1));
            self.set_selection(song, moved, primary);
        }
        ok
    }

    /// FL's Delete on the selected mixer tracks; the selection lands on a shown insert after the delete.
    pub fn delete_selected_tracks(&mut self, song: &mut Song, linked: mixer_ops::LinkedPlaylistTracks) -> i32 {
        let tracks = self.selection.clone();
        let first = tracks.iter().copied().min().unwrap_or(0);
        let deleted = mixer_ops::delete_tracks(song, &tracks, linked);
        if deleted > 0 {
            self.revealed = mixer_ops::revealed_after_delete(&self.revealed, &tracks);
            let first = mixer_ops::selection_after_delete(song, &self.revealed, first, self.show_used_only);
            self.set_selection(song, vec![first], first);
        }
        deleted
    }

    /// FL's Mixer menu "Trim unused tracks".
    pub fn trim_unused_tracks(&mut self, song: &mut Song, mode: mixer_ops::TrimUnused) -> i32 {
        let removed = mixer_ops::trim_unused_tracks(song, mode);
        if removed > 0 {
            self.revealed.clear();
            let count = song.mixer.size() as i32;
            let at = self.selected.clamp(0, (count - 1).max(0));
            self.set_selection(song, vec![at], at);
        }
        removed
    }

    pub fn toggle_mute(&mut self, song: &mut Song, track: i32) {
        if track > 0 && (track as usize) < song.mixer.size() {
            let t = &mut song.mixer[track as usize];
            t.muted = !t.muted;
        }
    }

    pub fn toggle_solo(&mut self, song: &mut Song, track: i32) {
        if track > 0 && (track as usize) < song.mixer.size() {
            let t = &mut song.mixer[track as usize];
            t.solo = !t.solo;
        }
    }

    pub fn toggle_arm(&mut self, track: i32) {
        if track > 0 {
            if !self.armed.remove(&track) {
                self.armed.insert(track);
            }
        }
    }

    pub fn is_armed(&self, track: i32) -> bool {
        self.armed.contains(&track)
    }

    /// FL's "Unmute all": every mute is cleared; the previous states are returned to restore them.
    pub fn unmute_all(&mut self, song: &mut Song) -> Vec<(i32, bool)> {
        let mut saved = Vec::new();
        for t in 1..song.mixer.size() {
            let m = &mut song.mixer[t];
            if m.muted {
                saved.push((t as i32, true));
                m.muted = false;
            }
        }
        saved
    }

    pub fn restore_mutes(&mut self, song: &mut Song, saved: &[(i32, bool)]) {
        for &(t, muted) in saved {
            if t > 0 && (t as usize) < song.mixer.size() {
                song.mixer[t as usize].muted = muted;
            }
        }
    }

    /// FL's "Unsolo all": every solo is cleared; the previous states are returned to restore them.
    pub fn unsolo_all(&mut self, song: &mut Song) -> Vec<(i32, bool)> {
        let mut saved = Vec::new();
        for t in 1..song.mixer.size() {
            let m = &mut song.mixer[t];
            if m.solo {
                saved.push((t as i32, true));
                m.solo = false;
            }
        }
        saved
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::Song;

    fn song() -> Song {
        Song::make_default()
    }

    #[test]
    fn selection_always_keeps_the_primary() {
        let s = song();
        let count = s.mixer.size() as i32;
        let mut m = MixerState::default();
        m.set_selection(&s, vec![-1, 2, 2, count], 3);
        assert_eq!(m.selection, vec![2, 3]);
        assert_eq!(m.selected, 3);
        m.set_selection(&s, vec![5], 99);
        assert_eq!(m.selection, vec![5, count - 1]);
        assert_eq!(m.selected, count - 1);
    }

    #[test]
    fn left_right_step_over_hidden_inserts() {
        let s = song();
        let mut m = MixerState::default();
        m.selected = 3;
        m.selection = vec![3];
        assert_eq!(m.neighbour_of(&s, 1), 4);
        assert_eq!(m.neighbour_of(&s, -1), 2);
        m.hidden = vec![false; s.mixer.size() + 1];
        m.hidden[4] = true;
        m.hidden[5] = true;
        m.show_used_only = true;
        assert_eq!(m.neighbour_of(&s, 1), 6);
        assert_eq!(m.neighbour_of(&s, -1), 2);
    }

    #[test]
    fn layout_places_docked_strips_and_the_add_button() {
        let s = song();
        let mut m = MixerState::default();
        m.layout_strips(&s);
        let count = s.mixer.size() as i32;
        assert_eq!(m.strip_xs.len() as i32, count + 1);
        assert_eq!(m.strip_xs[0], 4);
        assert!(m.strip_xs[1] >= 4 + m.spec().master_width);
        assert!(m.strip_xs[count as usize] > m.strip_xs[count as usize - 1]);
        assert!(m.content_width > m.strip_xs[count as usize]);
        assert_eq!(m.dock_block_start[1], m.strip_xs[0]); // the Master's dock starts at the left edge
        assert_eq!(m.pin_offset(&s, MixerDock::Middle, 100, 500), 0);
    }

    #[test]
    fn used_only_hides_unused_inserts_but_keeps_the_selected() {
        let s = song();
        let mut m = MixerState::default();
        m.show_used_only = true;
        m.selected = 7;
        m.selection = vec![7];
        m.layout_strips(&s);
        assert!(!m.is_hidden(0));
        assert!(!m.is_hidden(7));
        assert!(m.is_hidden(8));
        assert!(!m.is_hidden(1)); // a channel plays into it
        m.show_used_only = false;
        m.layout_strips(&s);
        assert!(!m.is_hidden(8));
    }

    #[test]
    fn mute_solo_and_restore() {
        let mut s = song();
        let mut m = MixerState::default();
        m.toggle_mute(&mut s, 1);
        m.toggle_mute(&mut s, 2);
        assert!(s.mixer[1].muted && s.mixer[2].muted);
        let saved = m.unmute_all(&mut s);
        assert_eq!(saved.len(), 2);
        assert!(!s.mixer[1].muted && !s.mixer[2].muted);
        m.restore_mutes(&mut s, &saved);
        assert!(s.mixer[1].muted && s.mixer[2].muted);
        m.toggle_solo(&mut s, 2);
        assert!(s.mixer[2].solo);
        let solos = m.unsolo_all(&mut s);
        assert_eq!(solos, vec![(2, true)]);
        assert!(!s.mixer[2].solo);
        m.toggle_mute(&mut s, 0); // the Master has no switch
        assert!(!s.mixer[0].muted);
    }

    #[test]
    fn move_delete_and_trim_the_selected_tracks() {
        let mut s = song();
        let mut m = MixerState::default();
        m.set_selection(&s, vec![3], 3);
        assert!(m.move_selected(&mut s, 1));
        assert_eq!(m.selection, vec![4]);
        assert_eq!((s.mixer[4].name.clone(), s.mixer[3].name.clone()), ("Insert 4".to_string(), "Insert 3".to_string()));

        assert!(m.delete_selected_tracks(&mut s, mixer_ops::LinkedPlaylistTracks::Unlink) > 0);
        assert!(!m.selection.is_empty());

        let before = s.mixer.size();
        let removed = m.trim_unused_tracks(&mut s, mixer_ops::TrimUnused::UnlinkedOnly);
        assert_eq!(s.mixer.size(), before - removed as usize);
    }

    #[test]
    fn layout_choices_change_the_widths() {        let mut m = MixerState::default();
        assert_eq!(m.spec().strip_width, 44);
        m.set_layout(Layout::Compact);
        assert_eq!(m.spec().strip_width, 20);
        assert_eq!(m.strip_width_of(0), m.spec().master_width);
        assert_eq!(m.strip_width_of(3), 20);
        m.set_visible_height(10);
        assert_eq!(m.visible_height, 300);
        m.set_visible_height(400);
        assert_eq!(m.visible_height, 400);
    }
}
