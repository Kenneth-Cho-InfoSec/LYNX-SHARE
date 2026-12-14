//! The toolbar's edit mode and its overflow menu as state machines. Port of the pure decisions of
//! `EditOverlay` and the overflow's live controls in `src/ui/Toolbar.cpp` / `ToolbarOverflow.inc`:
//! which press starts a resize, a menu or a drag, moving a panel among the shown ones, resizing,
//! dropping on the toolbar or the tray, the grip positions and the 15 Hz refresh of the live controls.
//! The JUCE overlay, tray and menu widgets are host glue.

use crate::toolbar_layout::{self, Group, Layout, MAX_PANEL_WIDTH};
use crate::toolbar_misc::Rect;

fn group_at(index: i32) -> Option<Group> {
    if index < 0 { None } else { toolbar_layout::GROUPS.get(index as usize).copied() }
}

/// A press in the edit overlay.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditPress {
    Resize(i32),
    Menu { group: Group, in_tray: bool },
    Drag { group: Group, in_tray: bool },
    None,
}

pub fn edit_press(grip: i32, left: bool, panel: i32, chip: i32, popup: bool) -> EditPress {
    if grip >= 0 && left {
        return EditPress::Resize(grip);
    }
    let (index, in_tray) = if panel >= 0 { (panel, false) } else { (chip, chip >= 0) };
    let Some(group) = group_at(index) else { return EditPress::None };
    if popup {
        return EditPress::Menu { group, in_tray };
    }
    EditPress::Drag { group, in_tray }
}

/// Moves `g` one place left (delta < 0) or right among the shown panels; true if the order changed.
pub fn move_panel(layout: &mut Layout, g: Group, delta: i32) -> bool {
    let shown: Vec<Group> = layout.entries.iter().filter(|e| e.shown).map(|e| e.group).collect();
    let Some(at) = shown.iter().position(|x| *x == g) else { return false };
    if delta < 0 && at > 0 {
        layout.place_before(g, Some(shown[at - 1]))
    } else if delta > 0 && at + 1 < shown.len() {
        if at + 2 < shown.len() {
            layout.place_before(g, Some(shown[at + 2]))
        } else {
            layout.place_before(g, None)
        }
    } else {
        false
    }
}

/// A width dragged from the grip: 40 px to the panel maximum.
pub fn resize_width(start: i32, delta: i32) -> i32 {
    (start + delta).clamp(40, MAX_PANEL_WIDTH)
}

/// Where a drag released.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditDrop {
    /// Onto the toolbar: show it, before this panel (None: at the end).
    ShowBefore(Option<Group>),
    /// Into the tray: hide it.
    Remove(Group),
    None,
}

/// The release: `drop_before` comes from [`toolbar_layout::drop_before`].
pub fn edit_drop(
    dragging: bool,
    group: Option<Group>,
    in_tray: bool,
    at_y: i32,
    toolbar_height: i32,
    over_tray: bool,
    drop_before: usize,
) -> EditDrop {
    let (true, Some(group)) = (dragging, group) else { return EditDrop::None };
    if (0..toolbar_height).contains(&at_y) {
        let before = if drop_before >= toolbar_layout::GROUP_COUNT { None } else { Some(toolbar_layout::GROUPS[drop_before]) };
        return EditDrop::ShowBefore(before);
    }
    if !in_tray && over_tray {
        return EditDrop::Remove(group);
    }
    EditDrop::None
}

/// The grip of a panel (or of the hint column, `target == GROUP_COUNT`), -1 for none.
pub fn grip_x(panels: &[Option<Rect>], fixed_right: i32, fixed_empty: bool, hint_width: Option<i32>, target: i32) -> i32 {
    if target == toolbar_layout::GROUP_COUNT as i32 {
        return if fixed_empty || hint_width.is_none() { -1 } else { fixed_right - 4 };
    }
    let Some(group) = group_at(target) else { return -1 };
    if !toolbar_layout::resizable(group) {
        return -1;
    }
    panels.get(target as usize).copied().flatten().filter(|r| r.w > 0 && r.h > 0).map_or(-1, |r| r.right() - 5)
}

/// The panel under (x, y): none below the toolbar's height, else the first panel containing it.
pub fn panel_at(panels: &[Rect], x: i32, y: i32, toolbar_height: i32) -> i32 {
    if y >= toolbar_height {
        return -1;
    }
    panels.iter().position(|r| r.contains((x, y))).map_or(-1, |i| i as i32)
}

/// The width a grip drag starts from: the hint column's width, or the panel's less its 10 px padding.
pub fn resize_start(is_hint: bool, hint_width: i32, panel_width: i32) -> i32 {
    if is_hint { hint_width } else { panel_width - 10 }
}

/// A drag starts after the press has moved more than 4 px with the left button down.
pub fn edit_drag_starts(pressed_group: i32, left: bool, dragging: bool, distance: i32) -> bool {
    pressed_group >= 0 && left && !dragging && distance > 4
}

/// A double-click in the edit overlay.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditDoubleClick {
    /// The grip's panel (or the hint column) gets its own width again (Auto).
    ResetWidth(i32),
    /// A tray chip is added or removed.
    Toggle(Group),
    None,
}

pub fn edit_double_click(grip: i32, chip: i32) -> EditDoubleClick {
    if grip >= 0 {
        EditDoubleClick::ResetWidth(grip)
    } else if let Some(group) = group_at(chip) {
        EditDoubleClick::Toggle(group)
    } else {
        EditDoubleClick::None
    }
}

/// Escape or Return leaves the edit mode.
pub fn edit_key(escape: bool, return_key: bool) -> bool {
    escape || return_key
}

/// The edit overlay's hint strip.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EditHint {
    pub text: String,
    pub value: String,
    pub has_menu: bool,
}

/// `EditOverlay::hintAt`: a grip's width hint, a panel's or a chip's hint, else the toolbar / tray hint.
pub fn edit_hint(grip: i32, panel: i32, chip: i32, chip_shown: bool, set_width: i32, y: i32, toolbar_height: i32) -> EditHint {
    if grip >= 0 {
        let name = if grip == toolbar_layout::GROUP_COUNT as i32 {
            "Hint bar".to_string()
        } else {
            toolbar_layout::GROUPS.get(grip as usize).map_or(String::new(), |g| toolbar_layout::group_name(*g).to_string())
        };
        return EditHint {
            text: format!("{name}: [LMB] drag to set its width  [2xLMB] its own width (Auto)"),
            value: if set_width > 0 { format!("{set_width} px") } else { "Auto".to_string() },
            has_menu: false,
        };
    }
    if let Some(group) = group_at(panel) {
        return EditHint {
            text: format!(
                "{}: [LMB] drag to move it  drag it into the tray to remove it  [RMB] menu",
                toolbar_layout::group_name(group)
            ),
            has_menu: true,
            ..EditHint::default()
        };
    }
    if let Some(group) = group_at(chip) {
        return EditHint {
            text: format!(
                "{}: {}",
                toolbar_layout::group_name(group),
                if chip_shown {
                    "on the toolbar  [2xLMB] remove it  [RMB] menu"
                } else {
                    "drag it onto the toolbar to add it there  [2xLMB] add it at the end  [RMB] menu"
                }
            ),
            has_menu: true,
            ..EditHint::default()
        };
    }
    EditHint {
        text: if y < toolbar_height {
            "Edit toolbar: the menu and the hint bar stay first  [Esc] done".to_string()
        } else {
            "Edit toolbar: drag panels to and from the toolbar  [Esc] done".to_string()
        },
        ..EditHint::default()
    }
}

/// The grip near (x, y), -1 for none.
pub fn grip_at(
    panels: &[Option<Rect>],
    fixed_right: i32,
    fixed_empty: bool,
    hint_width: Option<i32>,
    x: i32,
    y: i32,
    toolbar_height: i32,
) -> i32 {
    if y < 0 || y >= toolbar_height {
        return -1;
    }
    for t in 0..=toolbar_layout::GROUP_COUNT as i32 {
        let gx = grip_x(panels, fixed_right, fixed_empty, hint_width, t);
        if gx >= 0 && (x - gx).abs() <= 4 {
            return t;
        }
    }
    -1
}

// --- the edit overlay's tray ---------------------------------------------------------------------------

/// The tray's chip area: the tray reduced by 12 px sideways, 22 px off the top and 6 off the bottom, 390 px
/// kept at the right for the preset box and buttons, at most 60 px tall.
pub fn chip_area(tray: Rect) -> Rect {
    let mut area = Rect::new(tray.x + 12, tray.y, (tray.w - 24).max(0), tray.h);
    area.y += 22;
    area.h = (area.h - 22 - 6).max(0);
    area.w = (area.w - (390 + 12)).max(0);
    area.h = area.h.min(60);
    area
}

/// The bounds of tray chip `index` in `area`: 60…132 px wide, 6 px apart.
pub fn chip_bounds(index: usize, area: Rect) -> Rect {
    let w = (area.w / toolbar_layout::GROUP_COUNT as i32).clamp(60, 132);
    Rect::new(area.x + index as i32 * w, area.y, w - 6, area.h)
}

/// The tray chip under a point, -1 for none.
pub fn chip_at(p: (i32, i32), area: Rect) -> i32 {
    for g in 0..toolbar_layout::GROUP_COUNT {
        if chip_bounds(g, area).contains(p) {
            return g as i32;
        }
    }
    -1
}

/// The preset box's selected id: a matching user preset, else a factory preset, else nothing.
pub fn preset_selection(user_preset: i32, factory_preset: usize, factory_count: usize, user_preset_id: i32) -> i32 {
    if user_preset >= 0 {
        user_preset_id + user_preset
    } else if factory_preset < factory_count {
        factory_preset as i32 + 1
    } else {
        0
    }
}

/// A row of a panel's edit menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditMenuEntry {
    Remove,
    MoveLeft { enabled: bool },
    MoveRight { enabled: bool },
    Add,
}

pub fn edit_menu(shown: bool, in_tray: bool) -> Vec<EditMenuEntry> {
    if shown {
        vec![
            EditMenuEntry::Remove,
            EditMenuEntry::MoveLeft { enabled: !in_tray },
            EditMenuEntry::MoveRight { enabled: !in_tray },
        ]
    } else {
        vec![EditMenuEntry::Add]
    }
}

/// The accent line where a dragged panel would land, -1 for none. `panels` by group, `shown` the layout's
/// shown groups with their centres, `fixed_right` the hint column's right edge.
pub fn drop_line(
    dragging: bool,
    group: Option<Group>,
    drag_y: i32,
    toolbar_height: i32,
    panels: &[Rect],
    shown: &[(Group, i32)],
    drag_x: i32,
    fixed_right: i32,
) -> i32 {
    let Some(group) = group else { return -1 };
    if !dragging || drag_y < 0 || drag_y >= toolbar_height {
        return -1;
    }
    let mut last_right = -1;
    for &(g, _) in shown {
        let r = panels[g as usize];
        if g != group {
            last_right = last_right.max(r.right());
        }
    }
    let before = toolbar_layout::drop_before(shown, group, drag_x);
    if before >= toolbar_layout::GROUP_COUNT {
        if last_right >= 0 { last_right + 4 } else { fixed_right + 8 }
    } else {
        panels[toolbar_layout::GROUPS[before].as_usize()].x - 5
    }
}

// (Group has no as_usize; this keeps the index conversion in one place)
trait GroupIndex {
    fn as_usize(self) -> usize;
}
impl GroupIndex for Group {
    fn as_usize(self) -> usize {
        self as usize
    }
}

/// The overflow menu's live controls refresh at 15 Hz while the menu is open.
pub const OVERFLOW_REFRESH_HZ: i32 = 15;

/// A live-control row's ideal size: the icon, the name, the gap, the control and 8 px, and at least the
/// menu's item height (the control's height plus 6).
pub fn overflow_widget_size(text_width: i32, widget_width: i32, widget_height: i32, item_height: i32) -> (i32, i32) {
    (28 + text_width + 16 + widget_width + 8, item_height.max(widget_height + 6))
}

/// The live control in its row: the right 8 px kept free, centred vertically.
pub fn overflow_widget_bounds(width: i32, height: i32, widget_width: i32, widget_height: i32) -> Rect {
    Rect::new(width - 8 - widget_width, (height - widget_height) / 2, widget_width, widget_height)
}

/// The overflow menu's live controls: it refreshes 15 times a second (every other tick of the 30 Hz timer)
/// while it is open.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OverflowState {
    pub open: bool,
    pub ticks: i32,
    pub live: bool,
}

impl OverflowState {
    pub fn show(&mut self, live: bool) {
        self.open = true;
        self.live = live;
        self.ticks = 0;
    }
    pub fn hide(&mut self) {
        self.open = false;
        self.ticks = 0;
    }
    /// A 30 Hz tick: true when the live controls should be refreshed now.
    pub fn tick(&mut self) -> bool {
        if !self.open || !self.live {
            return false;
        }
        self.ticks += 1;
        if self.ticks >= 2 {
            self.ticks = 0;
            true
        } else {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presses_start_resize_menu_or_drag() {
        assert_eq!(edit_press(2, true, 1, -1, false), EditPress::Resize(2));
        assert_eq!(edit_press(2, false, 1, -1, false), EditPress::Drag { group: Group::Master, in_tray: false });
        assert_eq!(edit_press(-1, true, -1, 3, false), EditPress::Drag { group: Group::Snap, in_tray: true });
        assert_eq!(edit_press(-1, true, 1, -1, true), EditPress::Menu { group: Group::Master, in_tray: false });
        assert_eq!(edit_press(-1, true, -1, 3, true), EditPress::Menu { group: Group::Snap, in_tray: true });
        assert_eq!(edit_press(-1, true, -1, -1, false), EditPress::None);
        assert_eq!(edit_press(-1, true, 99, -1, false), EditPress::None);
    }

    #[test]
    fn moving_among_the_shown() {
        let mut l = Layout::make_default();
        // the shown order: transport, master, record, snap, windows, file, chord, meters, output
        assert!(move_panel(&mut l, Group::Master, -1));
        assert!(l.entries[1].group == Group::Master && l.entries[2].group == Group::Transport);
        assert!(move_panel(&mut l, Group::Master, 1));
        assert!(l.entries[1].group == Group::Transport && l.entries[2].group == Group::Master);
        // the second to last shown one goes to the end
        assert!(move_panel(&mut l, Group::Meters, 1));
        assert_eq!(l.entries.last().unwrap().group, Group::Meters);
        assert!(!move_panel(&mut l, Group::Pinned, 1)); // hidden: not among the shown
    }

    #[test]
    fn resizing_and_dropping() {
        assert_eq!(resize_width(100, 20), 120);
        assert_eq!(resize_width(10, 5), 40);
        assert_eq!(resize_width(800, 500), MAX_PANEL_WIDTH);
        let g = Group::Snap;
        assert_eq!(edit_drop(true, Some(g), false, 5, 40, false, 2), EditDrop::ShowBefore(Some(Group::Record)));
        assert_eq!(edit_drop(true, Some(g), false, 5, 40, false, toolbar_layout::GROUP_COUNT), EditDrop::ShowBefore(None));
        assert_eq!(edit_drop(true, Some(g), false, 50, 40, true, 0), EditDrop::Remove(g));
        assert_eq!(edit_drop(true, Some(g), true, 50, 40, true, 0), EditDrop::None);
        assert_eq!(edit_drop(false, Some(g), false, 5, 40, false, 0), EditDrop::None);
        assert_eq!(edit_drop(true, None, false, 5, 40, false, 0), EditDrop::None);
    }

    #[test]
    fn tray_chips_and_menus() {
        let tray = Rect::new(0, 20, 900, 100);
        let area = chip_area(tray);
        assert_eq!(area, Rect::new(12, 42, 474, 60));
        let c0 = chip_bounds(0, area);
        assert_eq!(c0, Rect::new(12, 42, 54, 60));
        assert_eq!(chip_at((20, 50), area), 0);
        assert_eq!(chip_at((999, 50), area), -1);
        assert_eq!(preset_selection(2, 99, 5, 1000), 1002);
        assert_eq!(preset_selection(-1, 3, 5, 1000), 4);
        assert_eq!(preset_selection(-1, 9, 5, 1000), 0);
        assert_eq!(
            edit_menu(true, false),
            vec![EditMenuEntry::Remove, EditMenuEntry::MoveLeft { enabled: true }, EditMenuEntry::MoveRight { enabled: true }]
        );
        assert_eq!(
            edit_menu(true, true),
            vec![EditMenuEntry::Remove, EditMenuEntry::MoveLeft { enabled: false }, EditMenuEntry::MoveRight { enabled: false }]
        );
        assert_eq!(edit_menu(false, false), vec![EditMenuEntry::Add]);
        let mut panels = vec![Rect::default(); toolbar_layout::GROUP_COUNT];
        panels[Group::Transport as usize] = Rect::new(0, 0, 100, 20);
        panels[Group::Master as usize] = Rect::new(100, 0, 80, 20);
        let shown = [(Group::Transport, 50), (Group::Master, 140)];
        assert_eq!(drop_line(true, Some(Group::Snap), 5, 40, &panels, &shown, 20, 300), -5);
        assert_eq!(drop_line(true, Some(Group::Snap), 5, 40, &panels, &shown, 999, 300), 184);
        assert_eq!(drop_line(false, Some(Group::Snap), 5, 40, &panels, &shown, 20, 300), -1);
        assert_eq!(drop_line(true, Some(Group::Snap), 50, 40, &panels, &shown, 20, 300), -1);
    }

    #[test]
    fn edit_hits_resize_start_and_drag_gate() {
        let mut panels = vec![Rect::default(); toolbar_layout::GROUP_COUNT];
        panels[Group::Master as usize] = Rect::new(10, 10, 50, 20);
        assert_eq!(panel_at(&panels, 20, 15, 40), Group::Master as i32);
        assert_eq!(panel_at(&panels, 20, 40, 40), -1);
        assert_eq!(panel_at(&panels, 99, 15, 40), -1);
        assert_eq!(resize_start(true, 123, 80), 123);
        assert_eq!(resize_start(false, 123, 80), 70);
        assert!(!edit_drag_starts(-1, true, false, 10));
        assert!(!edit_drag_starts(1, false, false, 10));
        assert!(!edit_drag_starts(1, true, true, 10));
        assert!(!edit_drag_starts(1, true, false, 4));
        assert!(edit_drag_starts(1, true, false, 5));
        assert_eq!(edit_double_click(2, 3), EditDoubleClick::ResetWidth(2));
        assert_eq!(edit_double_click(-1, Group::Snap as i32), EditDoubleClick::Toggle(Group::Snap));
        assert_eq!(edit_double_click(-1, -1), EditDoubleClick::None);
        assert_eq!(edit_double_click(-1, 99), EditDoubleClick::None);
        assert!(edit_key(true, false));
        assert!(edit_key(false, true));
        assert!(!edit_key(false, false));
    }

    #[test]
    fn edit_hints_and_overflow_widget_layout() {
        let grip = edit_hint(Group::Snap as i32, -1, -1, false, 100, 5, 40);
        assert_eq!(grip.text, "Snap and pattern: [LMB] drag to set its width  [2xLMB] its own width (Auto)");
        assert_eq!(grip.value, "100 px");
        assert!(!grip.has_menu);
        let hint = edit_hint(toolbar_layout::GROUP_COUNT as i32, -1, -1, false, 0, 5, 40);
        assert!(hint.text.starts_with("Hint bar:"));
        assert_eq!(hint.value, "Auto");
        let panel = edit_hint(-1, Group::Master as i32, -1, false, 0, 5, 40);
        assert_eq!(panel.text, "Master volume and pitch: [LMB] drag to move it  drag it into the tray to remove it  [RMB] menu");
        assert!(panel.has_menu);
        let chip = edit_hint(-1, -1, Group::Snap as i32, true, 0, 5, 40);
        assert!(chip.text.starts_with("Snap and pattern: on the toolbar"));
        assert!(chip.has_menu);
        let tray = edit_hint(-1, -1, -1, false, 0, 50, 40);
        assert_eq!(tray.text, "Edit toolbar: drag panels to and from the toolbar  [Esc] done");
        assert!(!tray.has_menu);
        assert_eq!(edit_hint(-1, -1, -1, false, 0, 5, 40).text, "Edit toolbar: the menu and the hint bar stay first  [Esc] done");

        assert_eq!(overflow_widget_size(100, 60, 20, 24), (212, 26));
        assert_eq!(overflow_widget_size(0, 10, 10, 30), (62, 30));
        assert_eq!(overflow_widget_bounds(300, 26, 60, 20), Rect::new(232, 3, 60, 20));
        assert_eq!(OVERFLOW_REFRESH_HZ, 15);
    }

    #[test]
    fn grips_and_overflow_refresh() {
        let mut panels = vec![None; toolbar_layout::GROUP_COUNT];
        panels[Group::Snap as usize] = Some(Rect::new(10, 0, 100, 20));
        panels[Group::Master as usize] = Some(Rect::new(110, 0, 80, 20));
        assert_eq!(grip_x(&panels, 200, false, Some(100), Group::Snap as i32), 105);
        assert_eq!(grip_x(&panels, 200, false, Some(100), Group::Master as i32), -1); // master is not resizable
        assert_eq!(grip_x(&panels, 200, false, Some(100), toolbar_layout::GROUP_COUNT as i32), 196);
        assert_eq!(grip_x(&panels, 200, true, None, toolbar_layout::GROUP_COUNT as i32), -1);
        assert_eq!(grip_at(&panels, 200, false, Some(100), 106, 10, 40), Group::Snap as i32);
        assert_eq!(grip_at(&panels, 200, false, Some(100), 106, 50, 40), -1);
        assert_eq!(grip_at(&panels, 200, false, Some(100), 196, 10, 40), toolbar_layout::GROUP_COUNT as i32);

        let mut o = OverflowState::default();
        assert!(!o.tick());
        o.show(true);
        assert!(!o.tick());
        assert!(o.tick());
        assert!(!o.tick());
        assert!(o.tick());
        o.show(false);
        assert!(!o.tick());
        o.hide();
        assert!(!o.open);
    }
}
