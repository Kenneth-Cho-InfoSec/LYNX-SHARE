//! The Chord lane of the Playlist: block geometry, hit testing (body / right edge), the move / resize drag state
//! machine, placing a new chord on the bar under a tick, and the working range and selected clips its commands read.
//! Port of the JUCE-free logic of `src/ui/ChordLane190pf.h`; the menus and painting are host glue. The chord model is
//! `lynx_core::song::chordlane`.

use crate::window_places::Rect;
use lynx_core::song::chordlane;
use lynx_core::song::clip::ClipKind;
use lynx_core::song::project::SongChord;
use lynx_core::song::Song;

/// The lane's look (the Playlist's layout).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Look {
    Fl,
    Live,
    #[default]
    Simple,
}

/// What the lane needs from the Playlist view around it.
pub trait Host {
    fn header_width(&self) -> i32;
    fn height(&self) -> i32;
    fn look(&self) -> Look;
    fn tick_to_x(&self, tick: f64) -> f64;
    fn x_to_tick(&self, x: i32) -> f64;
    fn snap(&self, tick: f64, snap: bool) -> i64;
}

/// A chord's block over the time line.
pub fn block_of(h: &dyn Host, c: &SongChord) -> Rect {
    let x0 = h.tick_to_x(c.start as f64);
    let x1 = h.tick_to_x(c.end() as f64);
    if h.look() == Look::Simple {
        Rect::new(x0 as i32 + 1, 3, (x1 - x0 - 2.0).max(2.0) as i32, h.height() - 6)
    } else {
        Rect::new(x0 as i32, 1, (x1 - x0).max(1.0) as i32, h.height() - 2)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HitPart {
    None,
    Body,
    Edge,
    Header,
    Lane,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hit {
    pub chord: i32,
    pub part: HitPart,
}

impl Default for Hit {
    fn default() -> Self {
        Self { chord: -1, part: HitPart::None }
    }
}

/// The chord or edge under a point (the 4 px right edge resizes a block wider than 10 px).
pub fn hit_at(h: &dyn Host, list: &[SongChord], p: (i32, i32)) -> Hit {
    if p.0 < h.header_width() {
        return Hit { chord: -1, part: HitPart::Header };
    }
    for (i, c) in list.iter().enumerate() {
        let r = block_of(h, c);
        if ((p.0 - (r.x + r.w)) as f64).abs() <= 4.0 && r.w > 10 {
            return Hit { chord: i as i32, part: HitPart::Edge };
        }
        if p.0 >= r.x && p.0 < r.x + r.w {
            return Hit { chord: i as i32, part: HitPart::Body };
        }
    }
    Hit { chord: -1, part: HitPart::Lane }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Drag {
    None,
    Move,
    Resize,
}

/// What a release writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    None,
    Resize { index: i32, end: i64 },
    Move { index: i32, at: i64 },
}

/// The lane's drag gesture.
#[derive(Clone, Debug, Default)]
pub struct ChordLane {
    pub drag: Drag,
    pub drag_uid: u64,
    pub selected_uid: u64,
    pub grab_ticks: f64,
    pub drag_start: i64,
    pub resize_end: i64,
    pub moved: bool,
}

impl Default for Drag {
    fn default() -> Self {
        Drag::None
    }
}

impl ChordLane {
    pub fn selected(&self, list: &[SongChord]) -> i32 {
        chordlane::index_of_uid(list, self.selected_uid)
    }

    pub fn select(&mut self, list: &[SongChord], index: i32) {
        self.selected_uid = if index >= 0 && (index as usize) < list.len() { list[index as usize].uid } else { 0 };
    }

    fn snapped(h: &dyn Host, tick: f64) -> i64 {
        h.snap(tick.max(0.0), true).max(0)
    }

    /// A press on a hit: starts a move (body) or resize (right edge) of that chord.
    pub fn press(&mut self, h: &dyn Host, list: &[SongChord], hit: Hit, x: i32) {
        self.drag = Drag::None;
        self.moved = false;
        if hit.chord < 0 {
            self.select(list, -1);
            return;
        }
        self.select(list, hit.chord);
        let c = list[hit.chord as usize].clone();
        self.drag_uid = c.uid;
        if hit.part == HitPart::Edge {
            self.drag = Drag::Resize;
            self.resize_end = c.end();
        } else {
            self.drag = Drag::Move;
            self.grab_ticks = h.x_to_tick(x) - c.start as f64;
            self.drag_start = c.start;
        }
    }

    /// A drag: the resize's end (snapped, after the chord's start) or the moved start.
    pub fn drag(&mut self, h: &dyn Host, list: &[SongChord], x: i32, distance_from_press: i32) {
        let index = chordlane::index_of_uid(list, self.drag_uid);
        if index < 0 {
            return;
        }
        let c = &list[index as usize];
        match self.drag {
            Drag::Resize => {
                self.resize_end = Self::snapped(h, h.x_to_tick(x)).max(c.start + 1);
            }
            Drag::Move => {
                self.moved = self.moved || distance_from_press > 3;
                self.drag_start = Self::snapped(h, h.x_to_tick(x) - self.grab_ticks);
            }
            Drag::None => {}
        }
    }

    /// A release: the command to apply (none when nothing moved).
    pub fn release(&mut self, list: &[SongChord]) -> Change {
        let was = self.drag;
        self.drag = Drag::None;
        let index = chordlane::index_of_uid(list, self.drag_uid);
        self.moved = false;
        if index < 0 {
            return Change::None;
        }
        match was {
            Drag::Resize => Change::Resize { index, end: self.resize_end },
            Drag::Move => Change::Move { index, at: self.drag_start },
            Drag::None => Change::None,
        }
    }

    /// Applies a release to the song's chords (one edit).
    pub fn apply(song: &mut Song, change: Change) -> bool {
        let list = song.chords();
        match change {
            Change::None => false,
            Change::Resize { index, end } => {
                if index < 0 || index as usize >= list.len() {
                    return false;
                }
                let c = &mut list[index as usize];
                c.length = (end - c.start).max(1);
                true
            }
            Change::Move { index, at } => {
                if index < 0 || index as usize >= list.len() || at < 0 {
                    return false;
                }
                let mut c = list[index as usize].clone();
                list.remove(index as usize);
                c.start = at;
                chordlane::put(list, c) >= 0
            }
        }
    }

    /// A new block at `tick`: from the bar line there to the next bar (or the next chord when it starts sooner).
    pub fn add_chord_at(song: &mut Song, tick: i64, harmony: SongChord) -> u64 {
        let bar = song.bar_at(tick.max(0));
        let mut c = harmony;
        c.start = bar.tick;
        c.length = bar.length.max(1);
        let list = song.chords();
        let inside = chordlane::index_at(list, c.start);
        if inside >= 0 && list[inside as usize].start < c.start {
            c.start = c.start.max(list[inside as usize].start);
        }
        for other in list.iter() {
            if other.start > c.start && other.start < c.end() {
                c.length = other.start - c.start;
            }
        }
        let i = chordlane::put(song.chords(), c);
        if i >= 0 { song.chords_ref()[i as usize].uid } else { 0 }
    }

    /// The range the lane's commands work on: the time selection, else the song (to the end of its last clip).
    pub fn work_range(song: &Song) -> (i64, i64) {
        if song.loop_end > song.loop_start {
            return (song.loop_start, song.loop_end);
        }
        let mut end = 0;
        for c in song.playlist.as_slice() {
            if c.grid_slot < 0 && c.kind != ClipKind::Automation {
                end = end.max(c.end());
            }
        }
        (0, end)
    }

    /// The selected Playlist clips of a kind.
    pub fn selected_of(song: &Song, selection: &[i32], kind: ClipKind) -> Vec<i32> {
        selection
            .iter()
            .copied()
            .filter(|i| *i >= 0 && (*i as usize) < song.playlist.size() && song.playlist.as_slice()[*i as usize].kind == kind)
            .collect()
    }

    /// The span to detect chords in: the selected clips' when there is no time selection, else the working range.
    pub fn detect_span(song: &Song, selection: &[i32]) -> (i64, i64) {
        let (from, to) = Self::work_range(song);
        let clips = Self::selected_of(song, selection, ClipKind::Pattern);
        if clips.is_empty() || song.loop_end > song.loop_start {
            return (from, to);
        }
        let mut lo = i64::MAX;
        let mut hi = 0;
        for i in clips {
            let c = &song.playlist.as_slice()[i as usize];
            lo = lo.min(c.start);
            hi = hi.max(c.end());
        }
        (lo.min(from), hi.max(to))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_core::song::Clip;

    struct View {
        header: i32,
        height: i32,
        look: Look,
        pixels: f64,
    }
    impl Default for View {
        fn default() -> Self {
            Self { header: 100, height: 18, look: Look::Fl, pixels: 0.1 }
        }
    }
    impl Host for View {
        fn header_width(&self) -> i32 {
            self.header
        }
        fn height(&self) -> i32 {
            self.height
        }
        fn look(&self) -> Look {
            self.look
        }
        fn tick_to_x(&self, tick: f64) -> f64 {
            (self.header as f64 + tick * self.pixels).max(0.0)
        }
        fn x_to_tick(&self, x: i32) -> f64 {
            (x - self.header) as f64 / self.pixels
        }
        fn snap(&self, tick: f64, _snap: bool) -> i64 {
            tick.round() as i64
        }
    }

    fn song() -> Song {
        let mut s = Song::default();
        s.patterns.resize(2, Default::default());
        s
    }

    fn chord(start: i64, length: i64, uid: u64) -> SongChord {
        SongChord { start, length, root: 0, quality: 0, uid, ..SongChord::default() }
    }

    #[test]
    fn blocks_and_hits() {
        let h = View::default();
        let c = chord(1000, 1000, 1);
        assert_eq!(block_of(&h, &c), Rect::new(200, 1, 100, 16));
        let simple = View { look: Look::Simple, ..View::default() };
        assert_eq!(block_of(&simple, &c), Rect::new(201, 3, 98, 12));
        let list = vec![c, chord(2000, 1000, 2)];
        assert_eq!(hit_at(&h, &list, (250, 8)), Hit { chord: 0, part: HitPart::Body });
        assert_eq!(hit_at(&h, &list, (299, 8)), Hit { chord: 0, part: HitPart::Edge });
        assert_eq!(hit_at(&h, &list, (350, 8)), Hit { chord: 1, part: HitPart::Body });
        assert_eq!(hit_at(&h, &list, (10, 8)).part, HitPart::Header);
        assert_eq!(hit_at(&h, &list, (900, 8)).part, HitPart::Lane);
    }

    #[test]
    fn move_drag_snaps_and_writes() {
        let h = View::default();
        let mut s = song();
        s.chords().push(chord(0, 1000, 1));
        let mut lane = ChordLane::default();
        let list = s.chords_ref().to_vec();
        lane.press(&h, &list, hit_at(&h, &list, (100, 8)), 100);
        assert_eq!(lane.drag, Drag::Move);
        lane.drag(&h, &list, 300, 5);
        assert!(lane.moved);
        let change = lane.release(&list);
        assert!(matches!(change, Change::Move { at, .. } if at == 2000));
        assert!(ChordLane::apply(&mut s, change));
        assert_eq!(s.chords_ref()[0].start, 2000);
    }

    #[test]
    fn resize_keeps_at_least_one_tick() {
        let h = View::default();
        let mut s = song();
        s.chords().push(chord(1000, 1000, 1));
        let mut lane = ChordLane::default();
        let list = s.chords_ref().to_vec();
        lane.press(&h, &list, Hit { chord: 0, part: HitPart::Edge }, 300);
        assert_eq!(lane.drag, Drag::Resize);
        lane.drag(&h, &list, 150, 0);
        let change = lane.release(&list);
        assert!(matches!(change, Change::Resize { end, .. } if end == 1001));
        assert!(ChordLane::apply(&mut s, change));
        assert_eq!(s.chords_ref()[0].length, 1);
    }

    #[test]
    fn a_new_chord_takes_the_bar_up_to_the_next_one() {
        let mut s = song();
        let bar = s.bar_ticks();
        let uid = ChordLane::add_chord_at(&mut s, bar + 100, SongChord { root: 3, uid: 0, ..SongChord::default() });
        assert!(uid > 0);
        assert_eq!(s.chords_ref()[0].start, bar);
        assert_eq!(s.chords_ref()[0].length, bar);
        // a later one on the next bar
        ChordLane::add_chord_at(&mut s, 2 * bar, SongChord::default());
        assert_eq!(s.chords_ref().len(), 2);
        // one landing inside the first bar replaces that bar's chord
        ChordLane::add_chord_at(&mut s, bar + bar / 2, SongChord::default());
        assert_eq!(s.chords_ref().len(), 2);
        assert_eq!(s.chords_ref()[0].start, bar);
        assert_eq!(s.chords_ref()[1].start, 2 * bar);
    }

    #[test]
    fn work_range_and_selected_clips() {
        let mut s = song();
        let mut clip = Clip::default();
        clip.kind = ClipKind::Pattern;
        clip.start = 100;
        clip.length = 900;
        s.playlist.push(clip);
        assert_eq!(ChordLane::work_range(&s), (0, 1000));
        s.loop_start = 200;
        s.loop_end = 500;
        assert_eq!(ChordLane::work_range(&s), (200, 500));
        s.loop_end = 0;
        s.playlist.push(Clip { kind: ClipKind::Audio, start: 2000, length: 100, ..Clip::default() });
        assert_eq!(ChordLane::selected_of(&s, &[0, 1, 9], ClipKind::Pattern), vec![0]);
        // the audio clip extends the song's end, and so the detected span
        assert_eq!(ChordLane::detect_span(&s, &[0]), (0, 2100));
        s.playlist.edit()[0].start = 50;
        assert_eq!(ChordLane::detect_span(&s, &[0]), (0, 2100));
    }

    #[test]
    fn selection_follows_the_uid() {
        let mut lane = ChordLane::default();
        let list = vec![chord(0, 10, 7), chord(20, 10, 8)];
        lane.select(&list, 1);
        assert_eq!(lane.selected(&list), 1);
        lane.select(&list, -1);
        assert_eq!(lane.selected(&list), -1);
        lane.select(&list, 99);
        assert_eq!(lane.selected(&list), -1);
    }
}
