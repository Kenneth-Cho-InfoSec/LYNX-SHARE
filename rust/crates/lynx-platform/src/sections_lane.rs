//! The Sections lane of the Playlist: the geometry of its blocks and "+" button, hit testing, the drag state machine
//! (move / copy / replace / swap target) and the next section name. Port of the JUCE-free logic of
//! `src/ui/SectionsLane190ol.h`; the painting and the menus are host glue. The section commands themselves live in
//! `lynx_core::song::sections`.

use crate::window_places::Rect;
use lynx_core::song::sections::{self, PRESET_NAMES};
use lynx_core::song::project::SongSection;
use lynx_core::song::Song;

/// What the lane needs from the Playlist view it sits in.
pub trait LaneHost {
    fn header_width(&self) -> i32;
    fn height(&self) -> i32;
    fn simple(&self) -> bool;
    fn tick_to_x(&self, tick: f64) -> f64;
    fn x_to_tick(&self, x: i32) -> f64;
}

/// GarageBand's preset names in order (Intro, Verse, Chorus, Bridge, Outro).
pub fn section_preset_name(index: i32) -> &'static str {
    PRESET_NAMES[index.clamp(0, 4) as usize]
}

/// GarageBand's names in order (the first one no section has yet), then "Section N".
pub fn next_section_name(list: &[SongSection]) -> String {
    let taken = |name: &str| list.iter().any(|s| s.name == name);
    for i in 0..PRESET_NAMES.len() {
        let name = section_preset_name(i as i32);
        if !taken(name) {
            return name.to_string();
        }
    }
    let mut n = list.len() + 1;
    loop {
        let name = format!("Section {n}");
        if !taken(&name) {
            return name;
        }
        n += 1;
    }
}

/// The "+" button in the header column.
pub fn add_button(h: &dyn LaneHost) -> Rect {
    let size = if h.simple() { 24 } else { 14 };
    Rect::new(
        h.header_width() - size - if h.simple() { 10 } else { 4 },
        (h.height() - size) / 2,
        size,
        size,
    )
}

/// A section's block over the time line.
pub fn block_of(h: &dyn LaneHost, s: &SongSection) -> Rect {
    let x0 = h.tick_to_x(s.start as f64);
    let x1 = h.tick_to_x(s.end() as f64);
    if h.simple() {
        Rect::new(x0 as i32, 0, (x1 - x0).max(2.0) as i32, h.height() - 1)
    } else {
        Rect::new(x0 as i32, 1, (x1 - x0).max(1.0) as i32, h.height() - 2)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HitPart {
    None,
    Body,
    Edge,
    Add,
    Header,
    Lane,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hit {
    pub section: i32,
    pub part: HitPart,
}

impl Default for Hit {
    fn default() -> Self {
        Self { section: -1, part: HitPart::None }
    }
}

/// The block or button under a point (the 4 px right edge resizes).
pub fn hit_at(h: &dyn LaneHost, list: &[SongSection], p: (i32, i32)) -> Hit {
    if p.0 < h.header_width() {
        let add = add_button(h);
        let over = p.0 >= add.x - 3 && p.0 < add.x + add.w + 3 && p.1 >= add.y - 3 && p.1 < add.y + add.h + 3;
        return Hit { section: -1, part: if over { HitPart::Add } else { HitPart::Header } };
    }
    for (i, s) in list.iter().enumerate() {
        let r = block_of(h, s);
        if ((p.0 - (r.x + r.w)) as f64).abs() <= 4.0 && r.w > 10 {
            return Hit { section: i as i32, part: HitPart::Edge };
        }
        if p.0 >= r.x && p.0 < r.x + r.w {
            return Hit { section: i as i32, part: HitPart::Body };
        }
    }
    Hit { section: -1, part: HitPart::Lane }
}

/// Where a dragged section lands: before a section (list length: after the last) or onto one (swap / replace).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DropTarget {
    pub before: i32,
    pub onto: i32,
}

/// The tick of the boundary before section `before`.
pub fn boundary_tick(list: &[SongSection], before: i32) -> i64 {
    if list.is_empty() {
        return 0;
    }
    if before < list.len() as i32 {
        list[before as usize].start
    } else {
        list.last().unwrap().end()
    }
}

/// The drop target of a drag of `drag_uid` at `drag_x`: onto the middle half of another section, else the nearest edge.
pub fn drop_target(h: &dyn LaneHost, list: &[SongSection], drag_uid: u64, drag_x: i32, copy: bool) -> DropTarget {
    let mut t = DropTarget { before: -1, onto: -1 };
    let Some(index) = list.iter().position(|s| s.uid == drag_uid) else {
        return t;
    };
    let tick = h.x_to_tick(drag_x);
    let over = sections::index_at(list, tick as i64);
    if over >= 0 && over as usize != index {
        let s = &list[over as usize];
        let quarter = s.length as f64 / 4.0;
        if tick >= s.start as f64 + quarter && tick <= s.end() as f64 - quarter {
            t.onto = over;
            return t;
        }
    }
    let mut best = f64::MAX;
    for k in 0..=list.len() as i32 {
        let d = (boundary_tick(list, k) as f64 - tick).abs();
        if d < best {
            best = d;
            t.before = k;
        }
    }
    if !copy && (t.before == index as i32 || t.before == index as i32 + 1) {
        t.before = -1;
    }
    t
}

/// Ctrl (Option on macOS) copies a dragged section.
pub fn copy_modifier(ctrl: bool, mac: bool) -> bool {
    if mac { false } else { ctrl }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DragKind {
    None,
    Move,
    Resize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    None,
    Resize { index: i32, end: i64 },
    Move { index: i32, target: DropTarget, copy: bool, replace: bool },
}

/// The lane's drag gesture: what a press starts, what a drag updates and what a release does.
#[derive(Clone, Debug, Default)]
pub struct DragState {
    pub kind: DragKind,
    pub uid: u64,
    pub drag_x: i32,
    pub grab_offset: i32,
    pub moved: bool,
    pub copy: bool,
    pub replace: bool,
    pub resize_end: i64,
    pub selected_uid: u64,
}

impl Default for DragKind {
    fn default() -> Self {
        DragKind::None
    }
}

impl DragState {
    /// A press on a hit: a block starts a move, its right edge a resize, the "+" adds, empty space clears.
    pub fn press(&mut self, h: &dyn LaneHost, list: &[SongSection], hit: Hit) -> Action {
        self.kind = DragKind::None;
        self.moved = false;
        match hit.part {
            HitPart::Add => Action::None,
            HitPart::Body | HitPart::Edge => {
                let s = &list[hit.section as usize];
                self.selected_uid = s.uid;
                self.uid = s.uid;
                if hit.part == HitPart::Edge {
                    self.kind = DragKind::Resize;
                    self.resize_end = s.end();
                } else {
                    self.kind = DragKind::Move;
                    self.drag_x = h.tick_to_x(s.start as f64) as i32;
                    self.grab_offset = 0;
                }
                Action::None
            }
            _ => {
                self.selected_uid = 0;
                Action::None
            }
        }
    }

    /// A press at `x` with the grab offset from the block's left edge (what the C++ mouseDown stores).
    pub fn press_at(&mut self, h: &dyn LaneHost, list: &[SongSection], hit: Hit, x: i32) -> Action {
        let action = self.press(h, list, hit);
        if self.kind == DragKind::Move {
            if let Some(i) = list.iter().position(|s| s.uid == self.uid) {
                self.drag_x = x;
                self.grab_offset = x - block_of(h, &list[i]).x;
            }
        }
        action
    }

    /// A drag: the resize's end (snapped to a bar, never before the next bar) or the move's target.
    pub fn drag(&mut self, h: &dyn LaneHost, song: &Song, x: i32, ctrl: bool, shift: bool, mac: bool) {
        match self.kind {
            DragKind::Resize => {
                let list = song.sections_ref();
                let Some(i) = list.iter().position(|s| s.uid == self.uid) else {
                    return;
                };
                let s = &list[i];
                let nearest = sections::nearest_bar(song, h.x_to_tick(x).max(0.0) as i64);
                self.resize_end = nearest.max(sections::bars_after(song, s.start, 1));
            }
            DragKind::Move => {
                self.moved = self.moved || (x - self.drag_x).abs() > 3;
                self.drag_x = x;
                self.copy = copy_modifier(ctrl, mac);
                self.replace = shift;
            }
            DragKind::None => {}
        }
    }

    /// A release: the command the host applies (one `editSong`), or none when the drag changed nothing.
    pub fn release(&mut self, h: &dyn LaneHost, song: &Song, x: i32, ctrl: bool, shift: bool, mac: bool) -> Action {
        let was = self.kind;
        self.kind = DragKind::None;
        let list = song.sections_ref();
        let Some(index) = list.iter().position(|s| s.uid == self.uid) else {
            return Action::None;
        };
        match was {
            DragKind::Resize => Action::Resize { index: index as i32, end: self.resize_end },
            DragKind::Move if self.moved => {
                self.copy = copy_modifier(ctrl, mac);
                self.replace = shift;
                self.drag_x = x;
                let target = drop_target(h, &list, self.uid, x, self.copy);
                self.moved = false;
                if target.onto < 0 && target.before < 0 {
                    Action::None
                } else {
                    Action::Move { index: index as i32, target, copy: self.copy, replace: self.replace }
                }
            }
            _ => {
                self.moved = false;
                Action::None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Host {
        header: i32,
        height: i32,
        simple: bool,
        pixels: f64,
    }
    impl LaneHost for Host {
        fn header_width(&self) -> i32 {
            self.header
        }
        fn height(&self) -> i32 {
            self.height
        }
        fn simple(&self) -> bool {
            self.simple
        }
        fn tick_to_x(&self, tick: f64) -> f64 {
            tick * self.pixels
        }
        fn x_to_tick(&self, x: i32) -> f64 {
            x as f64 / self.pixels
        }
    }

    fn host() -> Host {
        Host { header: 100, height: 18, simple: false, pixels: 0.1 }
    }
    fn section(start: i64, length: i64, name: &str, uid: u64) -> SongSection {
        SongSection { start, length, name: name.to_string(), colour: 0, uid }
    }

    #[test]
    fn names_follow_garageband_then_number() {
        let mut list = Vec::new();
        assert_eq!(next_section_name(&list), "Intro");
        list.push(section(0, 10, "Intro", 1));
        list.push(section(10, 10, "Verse", 2));
        assert_eq!(next_section_name(&list), "Chorus");
        list.extend([section(20, 10, "Chorus", 3), section(30, 10, "Bridge", 4), section(40, 10, "Outro", 5)]);
        assert_eq!(next_section_name(&list), "Section 6");
        assert_eq!(section_preset_name(0), "Intro");
        assert_eq!(section_preset_name(99), "Outro");
    }

    #[test]
    fn blocks_and_hits() {
        let h = host();
        let list = vec![section(1000, 1000, "A", 1), section(2000, 1000, "B", 2)];
        assert_eq!(block_of(&h, &list[0]), Rect::new(100, 1, 100, 16));
        assert_eq!(add_button(&h), Rect::new(82, 2, 14, 14));
        assert_eq!(hit_at(&h, &list, (150, 8)), Hit { section: 0, part: HitPart::Body });
        assert_eq!(hit_at(&h, &list, (199, 8)), Hit { section: 0, part: HitPart::Edge });
        assert_eq!(hit_at(&h, &list, (250, 8)), Hit { section: 1, part: HitPart::Body });
        assert_eq!(hit_at(&h, &list, (84, 8)).part, HitPart::Add);
        assert_eq!(hit_at(&h, &list, (10, 8)).part, HitPart::Header);
        assert_eq!(hit_at(&h, &list, (500, 8)).part, HitPart::Lane);
    }

    #[test]
    fn drop_target_edges_and_onto() {
        let h = Host { pixels: 1.0, ..host() };
        let list = vec![section(0, 1000, "A", 1), section(1000, 1000, "B", 2), section(2000, 1000, "C", 3)];
        // onto B's middle
        let t = drop_target(&h, &list, 1, 1500, false);
        assert_eq!(t.onto, 1);
        // near the start: before A (but that is where it is: nothing)
        assert_eq!(drop_target(&h, &list, 1, 20, false), DropTarget { before: -1, onto: -1 });
        // near B's start from C: before B
        assert_eq!(drop_target(&h, &list, 3, 1050, false), DropTarget { before: 1, onto: -1 });
        // copying keeps "before itself" as a real target
        assert_eq!(drop_target(&h, &list, 1, 20, true), DropTarget { before: 0, onto: -1 });
    }

    #[test]
    fn drag_moves_a_section() {
        let h = host();
        let mut song = Song::default();
        song.sections().extend([section(0, 1000, "A", 1), section(1000, 1000, "B", 2), section(2000, 1000, "C", 3)]);
        let mut drag = DragState::default();
        let list = song.sections_ref().to_vec();
        drag.press_at(&h, &list, Hit { section: 0, part: HitPart::Body }, 20);
        assert_eq!(drag.kind, DragKind::Move);
        drag.drag(&h, &song, 2100, false, false, false);
        assert!(drag.moved);
        let action = drag.release(&h, &song, 2100, false, false, false);
        assert_eq!(action, Action::Move { index: 0, target: DropTarget { before: 3, onto: -1 }, copy: false, replace: false });
    }

    #[test]
    fn resize_snaps_to_bars() {
        let h = host();
        let mut song = Song::default();
        song.sections().extend([section(0, 1000, "A", 1), section(1000, 1000, "B", 2)]);
        let mut drag = DragState::default();
        let list = song.sections_ref().to_vec();
        drag.press_at(&h, &list, Hit { section: 0, part: HitPart::Edge }, 99);
        assert_eq!(drag.kind, DragKind::Resize);
        drag.drag(&h, &song, 900, false, false, false);
        let bar = song.bar_ticks();
        assert!(drag.resize_end >= bar);
        let action = drag.release(&h, &song, 900, false, false, false);
        assert!(matches!(action, Action::Resize { index: 0, .. }));
    }
}
