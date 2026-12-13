//! The plugin header's shared layout and the per-slot A / B / undo history: the fixed slot grid every native editor
//! uses (menu, mark, LED, title on the left; undo / redo / A / B / copy / preset / prev / next on the right), the
//! narrow-window preset bar, which part a point hits, and the snapshot undo / redo of one effect slot. Port of the
//! pure logic of `src/ui/PluginHeader.cpp`; painting and the menus are host glue.

/// A float rectangle in the header's coordinates.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl FRect {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }
    pub fn right(&self) -> f32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }
    pub fn centre(&self) -> (f32, f32) {
        (self.x + self.w / 2.0, self.y + self.h / 2.0)
    }
    pub fn centre_y(&self) -> f32 {
        self.y + self.h / 2.0
    }
    pub fn contains(&self, p: (f32, f32)) -> bool {
        p.0 >= self.x && p.0 < self.right() && p.1 >= self.y && p.1 < self.bottom()
    }
    pub fn is_empty(&self) -> bool {
        self.w <= 0.0 || self.h <= 0.0
    }
    pub fn with_right(&self, right: f32) -> Self {
        Self { w: right - self.x, ..*self }
    }
    pub fn with_centre(&self, centre: (f32, f32)) -> Self {
        Self { x: centre.0 - self.w / 2.0, y: centre.1 - self.h / 2.0, ..*self }
    }
}

/// A header narrower than this uses the compact grid.
pub const COMPACT_BELOW: f32 = 520.0;
pub const LED_DIAMETER: f32 = 7.0;

/// The parts of the preset bar.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Part {
    #[default]
    None,
    Undo,
    Redo,
    A,
    B,
    Copy,
    Preset,
    Prev,
    Next,
}

/// The header's slots: left slots count from the left edge, right ones from the right edge.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct HeaderSlots {
    pub compact: bool,
    pub menu: FRect,
    pub logo: FRect,
    pub title: FRect,
    /// The power LED's centre.
    pub led: (f32, f32),
    pub undo: FRect,
    pub redo: FRect,
    pub a: FRect,
    pub b: FRect,
    pub copy: FRect,
    pub preset: FRect,
    pub prev: FRect,
    pub next: FRect,
}

fn take(x: &mut f32, y: f32, h: f32, gap: f32, w: f32) -> FRect {
    *x -= gap + w;
    FRect::new(*x, y, w, h)
}

pub fn header_slots(header: FRect) -> HeaderSlots {
    let mut s = HeaderSlots { compact: header.w < COMPACT_BELOW, ..HeaderSlots::default() };
    let h = 20.0f32.min(header.h - 4.0);
    let y = header.centre_y() - h / 2.0;
    let x0 = header.x;
    let right = header.right();
    s.menu = FRect::new(x0 + 4.0, y, 16.0, h);
    let title_x;
    if s.compact {
        s.led = (x0 + 28.0, header.centre_y());
        title_x = x0 + 36.0;
    } else {
        s.logo = FRect::new(x0 + 22.0, header.y, 18.0, header.h);
        s.led = (x0 + 48.0, header.centre_y());
        title_x = x0 + 56.0;
    }
    let mut x = right;
    let c = s.compact;
    s.next = take(&mut x, y, h, 4.0, if c { 14.0 } else { 16.0 });
    s.prev = take(&mut x, y, h, 0.0, if c { 14.0 } else { 16.0 });
    s.preset = take(&mut x, y, h, 2.0, if c { 70.0 } else { 160.0 });
    if !c {
        s.copy = take(&mut x, y, h, 8.0, 30.0);
    }
    s.b = take(&mut x, y, h, if c { 6.0 } else { 2.0 }, if c { 16.0 } else { 18.0 });
    s.a = take(&mut x, y, h, 2.0, if c { 16.0 } else { 18.0 });
    s.redo = take(&mut x, y, h, if c { 6.0 } else { 8.0 }, if c { 16.0 } else { 18.0 });
    s.undo = take(&mut x, y, h, 0.0, if c { 16.0 } else { 18.0 });
    x -= if c { 4.0 } else { 6.0 };
    s.title = FRect::new(title_x, header.y, (x - title_x).max(0.0), header.h);
    s
}

/// The power LED's hit area: 14 px wide around it, between the menu / mark and the title.
pub fn led_hit_area(slots: &HeaderSlots) -> FRect {
    FRect::new(0.0, 0.0, 14.0, 18.0).with_centre(slots.led)
}

/// The preset bar's layout in a header strip.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PresetLayout {
    pub presets_shown: bool,
    pub r_undo: FRect,
    pub r_redo: FRect,
    pub r_a: FRect,
    pub r_b: FRect,
    pub r_copy: FRect,
    pub r_preset: FRect,
    pub r_prev: FRect,
    pub r_next: FRect,
}

impl Default for PresetLayout {
    fn default() -> Self {
        let e = FRect::default();
        Self { presets_shown: true, r_undo: e, r_redo: e, r_a: e, r_b: e, r_copy: e, r_preset: e, r_prev: e, r_next: e }
    }
}

impl PresetLayout {
    fn empty() -> FRect {
        FRect::default()
    }

    /// Right-aligned in `area`; returns the space left of it. `keep_left`: the width the caller needs at the left (its
    /// title): the copy button goes and the preset box shrinks before the bar eats into it.
    pub fn place(&mut self, area: FRect, with_presets: bool, keep_left: f32) -> FRect {
        self.presets_shown = with_presets;
        let h = 20.0f32.min(area.h - 4.0).max(0.0);
        let y = area.centre_y() - h / 2.0;
        let mut x = area.right() - 4.0;
        if with_presets {
            self.r_next = take(&mut x, y, h, 0.0, 18.0);
            self.r_prev = take(&mut x, y, h, 0.0, 18.0);
            x -= 2.0;
            let spare = area.w - keep_left - Self::narrow_width(true);
            let wanted = (area.w * 0.26).clamp(70.0, 180.0);
            let room = 70.0f32.max(70.0 + spare);
            self.r_preset = take(&mut x, y, h, 0.0, wanted.clamp(70.0, room));
            x -= 8.0;
        } else {
            self.r_next = Self::empty();
            self.r_prev = Self::empty();
            self.r_preset = Self::empty();
        }
        if area.w >= 420.0 && x - 37.0 - (18.0 + 18.0 + 8.0 + 20.0 + 20.0 + 6.0) - area.x >= keep_left {
            self.r_copy = take(&mut x, y, h, 0.0, 34.0);
            x -= 3.0;
        } else {
            self.r_copy = Self::empty();
        }
        self.r_b = take(&mut x, y, h, 0.0, 18.0);
        self.r_a = take(&mut x, y, h, 0.0, 18.0);
        x -= 8.0;
        self.r_redo = take(&mut x, y, h, 0.0, 20.0);
        self.r_undo = take(&mut x, y, h, 0.0, 20.0);
        x -= 6.0;
        area.with_right(area.x.max(x))
    }

    /// The bar in the header's fixed slot grid; returns the title's space.
    pub fn place_in_grid(&mut self, header: FRect, with_presets: bool) -> FRect {
        self.presets_shown = with_presets;
        let s = header_slots(header);
        self.r_undo = s.undo;
        self.r_redo = s.redo;
        self.r_a = s.a;
        self.r_b = s.b;
        self.r_copy = s.copy;
        if with_presets {
            self.r_preset = s.preset;
            self.r_prev = s.prev;
            self.r_next = s.next;
        } else {
            self.r_next = Self::empty();
            self.r_prev = Self::empty();
            self.r_preset = Self::empty();
        }
        s.title
    }

    /// The width the bar takes in a narrow window (no copy button, the preset box at its smallest).
    pub fn narrow_width(with_presets: bool) -> f32 {
        (if with_presets { 18.0 + 18.0 + 2.0 + 70.0 + 8.0 } else { 0.0 }) + 18.0 + 18.0 + 8.0 + 20.0 + 20.0 + 6.0 + 4.0
    }

    pub fn part_at(&self, p: (f32, f32)) -> Part {
        if self.r_undo.contains(p) {
            Part::Undo
        } else if self.r_redo.contains(p) {
            Part::Redo
        } else if self.r_a.contains(p) {
            Part::A
        } else if self.r_b.contains(p) {
            Part::B
        } else if self.r_copy.contains(p) {
            Part::Copy
        } else if self.presets_shown && self.r_preset.contains(p) {
            Part::Preset
        } else if self.presets_shown && self.r_prev.contains(p) {
            Part::Prev
        } else if self.presets_shown && self.r_next.contains(p) {
            Part::Next
        } else {
            Part::None
        }
    }

    pub fn contains(&self, p: (f32, f32)) -> bool {
        self.part_at(p) != Part::None
    }
}

/// One saved state of a slot.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Snapshot {
    pub params: Vec<f32>,
    pub state: Vec<u8>,
    pub preset_name: String,
}

/// The undo / redo history of one slot (in memory, for the session).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SlotHistory {
    pub kind: i32,
    pub undo: Vec<Snapshot>,
    pub redo: Vec<Snapshot>,
}

pub const MAX_STEPS: usize = 100;

/// Every slot's history, by (track, slot).
#[derive(Clone, Debug, Default)]
pub struct Histories {
    map: std::collections::BTreeMap<(i32, i32), SlotHistory>,
}

impl Histories {
    pub fn clear(&mut self) {
        self.map.clear();
    }

    fn history_of(&mut self, track: i32, slot: i32, kind: i32) -> &mut SlotHistory {
        let h = self.map.entry((track, slot)).or_default();
        if h.kind != kind {
            // another effect now sits in the slot
            *h = SlotHistory { kind, undo: Vec::new(), redo: Vec::new() };
        }
        h
    }

    pub fn get(&self, track: i32, slot: i32) -> Option<&SlotHistory> {
        self.map.get(&(track, slot))
    }

    pub fn can_undo(&self, track: i32, slot: i32, kind: i32) -> bool {
        self.get(track, slot).map(|h| h.kind == kind && !h.undo.is_empty()).unwrap_or(false)
    }

    pub fn can_redo(&self, track: i32, slot: i32, kind: i32) -> bool {
        self.get(track, slot).map(|h| h.kind == kind && !h.redo.is_empty()).unwrap_or(false)
    }

    /// Before an edit: records the current setting (changes closer than 0.6 s without a new gesture coalesce).
    /// Returns whether a snapshot was taken.
    pub fn will_edit(&mut self, track: i32, slot: i32, kind: i32, current: &Snapshot, gesture: &mut bool, last_edit: &mut u32, now: u32) -> bool {
        let take = *gesture || now.wrapping_sub(*last_edit) > 600;
        *gesture = false;
        *last_edit = now;
        if !take {
            return false;
        }
        let h = self.history_of(track, slot, kind);
        let mut took = false;
        if h.undo.last() != Some(current) {
            h.undo.push(current.clone());
            if h.undo.len() > MAX_STEPS {
                h.undo.remove(0);
            }
            took = true;
        }
        h.redo.clear();
        took
    }

    /// A click on undo / redo: the snapshot to restore, the current one going the other way.
    pub fn step(&mut self, track: i32, slot: i32, kind: i32, undo: bool, current: &Snapshot) -> Option<Snapshot> {
        let h = self.history_of(track, slot, kind);
        if undo {
            let snap = h.undo.pop()?;
            h.redo.push(current.clone());
            Some(snap)
        } else {
            let snap = h.redo.pop()?;
            h.undo.push(current.clone());
            Some(snap)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn header(w: f32) -> FRect {
        FRect::new(0.0, 0.0, w, 30.0)
    }

    #[test]
    fn the_slot_grid_is_fixed_and_compacts() {
        let s = header_slots(header(800.0));
        assert!(!s.compact);
        assert_eq!(s.menu, FRect::new(4.0, 5.0, 16.0, 20.0));
        assert_eq!(s.logo, FRect::new(22.0, 0.0, 18.0, 30.0));
        assert_eq!(s.led, (48.0, 15.0));
        // right to left: next, prev, preset, copy, B, A, redo, undo
        assert_eq!(s.next.right(), 800.0 - 4.0);
        assert_eq!(s.undo.x, s.redo.x - 18.0);
        assert!(s.copy.w > 0.0);
        assert_eq!(s.title.x, 56.0);
        assert!(s.title.w > 0.0);
        let c = header_slots(header(400.0));
        assert!(c.compact);
        assert_eq!(c.logo, FRect::default());
        assert_eq!(c.led, (28.0, 15.0));
        assert_eq!(c.copy, FRect::default());
        assert!(c.preset.w < s.preset.w);
        assert_eq!(led_hit_area(&s), FRect::new(41.0, 6.0, 14.0, 18.0));
    }

    #[test]
    fn the_preset_bar_places_right_to_left() {
        let mut l = PresetLayout::default();
        let left = l.place(FRect::new(0.0, 0.0, 800.0, 24.0), true, 100.0);
        assert!(left.w > 100.0);
        assert_eq!(l.r_next.right(), 796.0);
        assert_eq!(l.r_prev.right(), l.r_next.x);
        assert!(l.r_copy.w > 0.0);
        assert!(l.r_undo.x < l.r_redo.x);
        // a narrow strip drops the copy button
        let mut narrow = PresetLayout::default();
        narrow.place(FRect::new(0.0, 0.0, 300.0, 24.0), true, 100.0);
        assert_eq!(narrow.r_copy, FRect::default());
        assert_eq!(narrow.r_preset.w, 70.0);
        // no presets: only A / B / undo / redo
        let mut none = PresetLayout::default();
        none.place(FRect::new(0.0, 0.0, 800.0, 24.0), false, 0.0);
        assert_eq!(none.r_preset, FRect::default());
        assert!(!none.presets_shown);
    }

    #[test]
    fn the_grid_placement_matches_the_slots() {
        let h = header(800.0);
        let s = header_slots(h);
        let mut l = PresetLayout::default();
        let title = l.place_in_grid(h, true);
        assert_eq!(title, s.title);
        assert_eq!(l.r_undo, s.undo);
        assert_eq!(l.r_preset, s.preset);
        assert_eq!(l.part_at(s.undo.centre()), Part::Undo);
        assert_eq!(l.part_at(s.preset.centre()), Part::Preset);
        assert_eq!(l.part_at((400.0, 15.0)), Part::None);
        assert!(l.contains(s.a.centre()));
        assert!(!l.contains((400.0, 15.0)));
    }

    #[test]
    fn the_history_coalesces_edits_and_steps() {
        let mut h = Histories::default();
        let mut gesture = true;
        let mut last = 0u32;
        let a = Snapshot { params: vec![0.5], state: vec![1], preset_name: "A".into() };
        assert!(h.will_edit(0, 0, 7, &a, &mut gesture, &mut last, 1000));
        assert!(!gesture);
        // a second edit right after, without a new gesture: coalesced
        let b = Snapshot { params: vec![0.6], state: vec![1], preset_name: "A".into() };
        assert!(!h.will_edit(0, 0, 7, &b, &mut gesture, &mut last, 1100));
        // after 600 ms it records again
        assert!(h.will_edit(0, 0, 7, &b, &mut gesture, &mut last, 1800));
        assert!(h.can_undo(0, 0, 7));
        assert!(!h.can_redo(0, 0, 7));
        let now = Snapshot { params: vec![0.9], state: vec![1], preset_name: "A".into() };
        let back = h.step(0, 0, 7, true, &now).unwrap();
        assert_eq!(back, b);
        assert!(h.can_redo(0, 0, 7));
        let forward = h.step(0, 0, 7, false, &b).unwrap();
        assert_eq!(forward, now);
        // another effect in the slot: its own history
        assert!(!h.can_undo(0, 0, 8));
        assert!(h.step(0, 0, 8, true, &now).is_none());
    }

    #[test]
    fn the_history_keeps_at_most_100_steps() {
        let mut h = Histories::default();
        let mut gesture = true;
        let mut last = 0u32;
        for i in 0..120 {
            let snap = Snapshot { params: vec![i as f32], ..Snapshot::default() };
            h.will_edit(0, 0, 1, &snap, &mut gesture, &mut last, i * 1000);
        }
        assert_eq!(h.get(0, 0).unwrap().undo.len(), MAX_STEPS);
        assert_eq!(h.get(0, 0).unwrap().undo.first().unwrap().params, vec![20.0]);
    }
}
