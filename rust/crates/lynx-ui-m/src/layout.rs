//! The layout and small decisions of the window front ends that were still host glue: where each control of the
//! plugin monitor, the Loop Starter and the ADR panel sits, and the macOS menu model's key rules.
//!
//! The widgets themselves are the host's; these functions only decide their rectangles and flags.

use crate::window_host::Rect;

fn from_left(r: &mut Rect, n: i32) -> Rect {
    let w = n.min(r.w).max(0);
    let out = Rect::new(r.x, r.y, w, r.h);
    r.x += w;
    r.w -= w;
    out
}
fn from_right(r: &mut Rect, n: i32) -> Rect {
    let w = n.min(r.w).max(0);
    r.w -= w;
    Rect::new(r.x + r.w, r.y, w, r.h)
}
fn from_top(r: &mut Rect, n: i32) -> Rect {
    let h = n.min(r.h).max(0);
    let out = Rect::new(r.x, r.y, r.w, h);
    r.y += h;
    r.h -= h;
    out
}
fn from_bottom(r: &mut Rect, n: i32) -> Rect {
    let h = n.min(r.h).max(0);
    r.h -= h;
    Rect::new(r.x, r.y + r.h, r.w, h)
}
fn reduced(r: Rect, dx: i32, dy: i32) -> Rect {
    Rect::new(r.x + dx, r.y + dy, (r.w - 2 * dx).max(0), (r.h - 2 * dy).max(0))
}

/// The plugin monitor panel's controls.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PluginMonitorLayout {
    pub find_label: Rect,
    pub find: Rect,
    pub plugins_only: Rect,
    pub reset: Rect,
    pub reset_on_play: Rect,
    pub freeze: Rect,
    pub total: Rect,
    pub note: Rect,
    pub dropout_line: Option<Rect>,
    pub viewport: Rect,
    pub table: Rect,
}

/// `PluginMonitorPanel::resized`.
pub fn plugin_monitor_layout(bounds: Rect, dropout_visible: bool, scrollbar: i32, table_ideal_height: i32) -> PluginMonitorLayout {
    let mut area = reduced(bounds, 14, 12);
    let mut top = from_top(&mut area, 28);
    let find_label = from_left(&mut top, 44);
    let find = from_left(&mut top, 200);
    let _ = from_left(&mut top, 12);
    let plugins_only = from_left(&mut top, 120);
    let reset = from_right(&mut top, 80);
    let _ = from_right(&mut top, 8);
    let reset_on_play = from_right(&mut top, 124);
    let _ = from_right(&mut top, 6);
    let freeze = from_right(&mut top, 84);
    let _ = from_top(&mut area, 10);
    let mut bottom = from_bottom(&mut area, 20);
    let half = bottom.w / 2;
    let total = from_left(&mut bottom, half);
    let note = bottom;
    let dropout_line = if dropout_visible {
        let _ = from_bottom(&mut area, 2);
        Some(from_bottom(&mut area, 34))
    } else {
        None
    };
    let _ = from_bottom(&mut area, 6);
    let viewport = area;
    let table = Rect::new(
        area.x,
        area.y,
        (area.w - if table_ideal_height > area.h { scrollbar } else { 0 }).max(0),
        area.h.max(table_ideal_height),
    );
    PluginMonitorLayout {
        find_label,
        find,
        plugins_only,
        reset,
        reset_on_play,
        freeze,
        total,
        note,
        dropout_line,
        viewport,
        table,
    }
}

/// One Loop Starter channel row.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LoopRowLayout {
    pub name: Rect,
    pub category: Rect,
    pub dice: Rect,
    pub steps: Rect,
    pub locked: Rect,
}

/// The Loop Starter panel's controls.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LoopStarterLayout {
    pub genre: Rect,
    pub new_loop: Rect,
    pub dice: Rect,
    pub steps: Rect,
    pub send: Rect,
    pub info: Rect,
    pub rows: Vec<LoopRowLayout>,
}

/// `LoopStarterPanel::resized`.
pub fn loop_starter_layout(bounds: Rect, rows: usize) -> LoopStarterLayout {
    let mut r = reduced(bounds, 10, 10);
    let mut top = from_top(&mut r, 24);
    let _ = from_left(&mut top, 60);
    let genre = from_left(&mut top, 170);
    let _ = from_left(&mut top, 8);
    let new_loop = from_left(&mut top, 110);
    let _ = from_top(&mut r, 8);
    let mut tools = from_top(&mut r, 26);
    let dice = from_left(&mut tools, 34);
    let _ = from_left(&mut tools, 6);
    let steps = from_left(&mut tools, 130);
    let _ = from_left(&mut tools, 6);
    let send = from_left(&mut tools, 140);
    let _ = from_top(&mut r, 6);
    let info = from_top(&mut r, 20);
    let _ = from_top(&mut r, 4);
    let mut row_layouts = Vec::with_capacity(rows);
    for _ in 0..rows {
        let mut line = from_top(&mut r, 26);
        let _ = from_top(&mut r, 3);
        let name = from_left(&mut line, 150);
        let category = reduced(from_left(&mut line, 130), 0, 1);
        let _ = from_left(&mut line, 6);
        let dice = from_left(&mut line, 28);
        let _ = from_left(&mut line, 4);
        let steps = from_left(&mut line, 64);
        let _ = from_left(&mut line, 6);
        let locked = from_left(&mut line, 90);
        row_layouts.push(LoopRowLayout { name, category, dice, steps, locked });
    }
    LoopStarterLayout { genre, new_loop, dice, steps, send, info, rows: row_layouts }
}

/// The ADR panel's controls.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AdrLayout {
    pub rehearse: Rect,
    pub record: Rect,
    pub play: Rect,
    pub stop: Rect,
    pub pre_label: Rect,
    pub pre_box: Rect,
    pub post_label: Rect,
    pub post_box: Rect,
    pub beeps: Rect,
    pub streamer: Rect,
    pub punch: Rect,
    pub cycle: Rect,
    pub guide_label: Rect,
    pub guide_box: Rect,
    pub phones_label: Rect,
    pub phones_box: Rect,
    pub input_label: Rect,
    pub input_box: Rect,
    pub status: Rect,
    pub add: Rect,
    pub in_button: Rect,
    pub out_button: Rect,
    pub delete: Rect,
    pub import: Rect,
    pub export: Rect,
    pub table: Rect,
    pub character_editor: Rect,
    pub notes_editor: Rect,
    pub line_editor: Rect,
    pub use_take: Rect,
    pub circle_take: Rect,
    pub rate_take: Rect,
    pub rename_take: Rect,
    pub delete_take: Rect,
    pub align: Rect,
    pub comp_button: Rect,
    pub comp: Rect,
    pub takes: Rect,
}

/// `AdrPanel::resized`.
pub fn adr_layout(bounds: Rect) -> AdrLayout {
    let mut r = reduced(bounds, 6, 6);
    let mut bar = from_top(&mut r, 30);
    let mut buttons = [Rect::default(); 4];
    for b in &mut buttons {
        *b = from_left(&mut bar, 92);
        let _ = from_left(&mut bar, 4);
    }
    let _ = from_left(&mut bar, 12);
    let pre_label = from_left(&mut bar, 56);
    let pre_box = from_left(&mut bar, 64);
    let _ = from_left(&mut bar, 6);
    let post_label = from_left(&mut bar, 60);
    let post_box = from_left(&mut bar, 64);
    let _ = from_left(&mut bar, 12);
    let mut toggles = [Rect::default(); 4];
    for t in &mut toggles {
        *t = from_left(&mut bar, 86);
    }
    let _ = from_top(&mut r, 6);
    let mut bar2 = from_top(&mut r, 28);
    let guide_label = from_left(&mut bar2, 50);
    let guide_box = from_left(&mut bar2, 200);
    let _ = from_left(&mut bar2, 10);
    let phones_label = from_left(&mut bar2, 80);
    let phones_box = from_left(&mut bar2, 200);
    let _ = from_left(&mut bar2, 10);
    let input_label = from_left(&mut bar2, 100);
    let input_box = from_left(&mut bar2, 200);
    let _ = from_top(&mut r, 10);
    let status = from_bottom(&mut r, 20);
    let right_w = (r.w * 2 / 5).max(340);
    let mut right = from_right(&mut r, right_w);
    let _ = from_right(&mut r, 8);
    let mut buttons_row = from_bottom(&mut r, 28);
    let mut left_buttons = [Rect::default(); 6];
    for b in &mut left_buttons {
        let w = buttons_row.w.min(100);
        *b = from_left(&mut buttons_row, w);
        let _ = from_left(&mut buttons_row, 4);
    }
    let _ = from_bottom(&mut r, 4);
    let table = r;
    let mut top = from_top(&mut right, 24);
    let third = top.w / 3;
    let character_editor = from_left(&mut top, third);
    let _ = from_left(&mut top, 4);
    let notes_editor = top;
    let _ = from_top(&mut right, 4);
    let line_editor = from_top(&mut right, 80);
    let _ = from_top(&mut right, 6);
    let mut take_buttons = from_bottom(&mut right, 28);
    let bw = take_buttons.w / 4;
    let mut takes4 = [Rect::default(); 4];
    for b in &mut takes4 {
        *b = reduced(from_left(&mut take_buttons, bw), 2, 0);
    }
    let _ = from_bottom(&mut right, 4);
    let mut take_buttons2 = from_bottom(&mut right, 28);
    let bw2 = take_buttons2.w / 3;
    let mut takes3 = [Rect::default(); 3];
    for b in &mut takes3 {
        *b = reduced(from_left(&mut take_buttons2, bw2), 2, 0);
    }
    let _ = from_bottom(&mut right, 6);
    let comp_h = (right.h / 3).clamp(60, 140);
    let comp = from_bottom(&mut right, comp_h);
    let _ = from_bottom(&mut right, 6);
    let takes = right;
    AdrLayout {
        rehearse: buttons[0],
        record: buttons[1],
        play: buttons[2],
        stop: buttons[3],
        pre_label,
        pre_box,
        post_label,
        post_box,
        beeps: toggles[0],
        streamer: toggles[1],
        punch: toggles[2],
        cycle: toggles[3],
        guide_label,
        guide_box,
        phones_label,
        phones_box,
        input_label,
        input_box,
        status,
        add: left_buttons[0],
        in_button: left_buttons[1],
        out_button: left_buttons[2],
        delete: left_buttons[3],
        import: left_buttons[4],
        export: left_buttons[5],
        table,
        character_editor,
        notes_editor,
        line_editor,
        use_take: takes4[0],
        circle_take: takes4[1],
        rate_take: takes4[2],
        rename_take: takes4[3],
        delete_take: takes3[0],
        align: takes3[1],
        comp_button: takes3[2],
        comp,
        takes,
    }
}

/// Whether macOS can take a key as a menu item's key equivalent (`MacMenuModel::usableKey`): a valid key with a
/// positive code, not Backspace or Delete, whose character (or code) is a valid Unicode scalar.
pub fn usable_key(valid: bool, key_code: i32, text_character: u32, backspace: i32, delete: i32) -> bool {
    if !valid || key_code <= 0 || key_code == backspace || key_code == delete {
        return false;
    }
    let c = if text_character != 0 { text_character } else { key_code as u32 };
    c > 0 && c < 0x11_0000 && !(0xD800..=0xDFFF).contains(&c)
}

/// The command id the macOS menu model gives a key: `0x4c590000 + existing + 1`.
pub fn mac_command_id(existing: usize) -> i32 {
    0x4c59_0000 + existing as i32 + 1
}

/// The id of a menu bar index (`MainComponent::barMenuId`): the Window menu sits before Help while it shows.
pub fn bar_menu_id(bar_index: i32, window_menu_shown: bool, main_menus: &[String]) -> String {
    let mut index = bar_index;
    if window_menu_shown {
        if index == 7 {
            return "Window".into();
        }
        if index > 7 {
            index -= 1;
        }
    }
    usize::try_from(index)
        .ok()
        .and_then(|i| main_menus.get(i))
        .cloned()
        .unwrap_or_else(|| "Help".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plugin_monitor_rows_and_viewport() {
        let l = plugin_monitor_layout(Rect::new(0, 0, 840, 380), true, 12, 500);
        assert_eq!(l.find_label, Rect::new(14, 12, 44, 28));
        assert_eq!(l.find, Rect::new(58, 12, 200, 28));
        assert_eq!(l.plugins_only.x, 270);
        assert_eq!(l.reset, Rect::new(840 - 14 - 80, 12, 80, 28));
        assert_eq!(l.freeze.x, 840 - 14 - 80 - 8 - 124 - 6 - 84);
        assert_eq!(l.total.h, 20);
        assert!(l.dropout_line.unwrap().h == 34);
        assert_eq!(l.table.w, l.viewport.w - 12); // the table is taller than the viewport
        let l = plugin_monitor_layout(Rect::new(0, 0, 840, 380), false, 12, 100);
        assert!(l.dropout_line.is_none());
        assert_eq!(l.table.w, l.viewport.w);
        assert_eq!(l.table.h, l.viewport.h);
    }

    #[test]
    fn loop_starter_rows() {
        let l = loop_starter_layout(Rect::new(0, 0, 600, 400), 2);
        assert_eq!(l.genre, Rect::new(70, 10, 170, 24));
        assert_eq!(l.new_loop.x, 70 + 170 + 8);
        assert_eq!(l.dice, Rect::new(10, 10 + 24 + 8, 34, 26));
        assert_eq!(l.rows.len(), 2);
        let first = l.rows[0];
        // 150 name + 130 category + 6 + 28 dice + 4 + 64 steps + 6 + 90 locked
        assert_eq!(first.name.w, 150);
        assert_eq!(first.category.x, 10 + 150);
        assert_eq!(first.category.h, 24); // reduced by 1 vertically
        assert_eq!(first.locked.x + first.locked.w, 10 + 150 + 130 + 6 + 28 + 4 + 64 + 6 + 90);
        assert_eq!(l.rows[1].name.y, first.name.y + 26 + 3);
    }

    #[test]
    fn adr_panel_splits_the_right_column() {
        let l = adr_layout(Rect::new(0, 0, 1000, 700));
        let mut r = reduced(Rect::new(0, 0, 1000, 700), 6, 6);
        let _ = from_top(&mut r, 30);
        let _ = from_top(&mut r, 6);
        let _ = from_top(&mut r, 28);
        let _ = from_top(&mut r, 10);
        let _ = from_bottom(&mut r, 20);
        let right_w = (r.w * 2 / 5).max(340);
        let right = from_right(&mut r, right_w);
        assert_eq!(l.takes.x + l.takes.w, right.x + right.w);
        assert_eq!(l.takes.y + l.takes.h, l.comp.y - 6);
        assert_eq!(l.comp.h, 138); // right height 414 / 3, inside 60..140
        assert_eq!(l.character_editor.w, right.w / 3);
        assert_eq!(l.character_editor.x + l.character_editor.w + 4, l.notes_editor.x);
        assert_eq!(l.pre_label.x, 6 + 4 * (92 + 4) + 12);
    }

    #[test]
    fn mac_menu_key_rules() {
        assert!(usable_key(true, 65, 'A' as u32, 8, 127));
        assert!(usable_key(true, 65, 0, 8, 127)); // the code as the character
        assert!(!usable_key(false, 65, 'A' as u32, 8, 127));
        assert!(!usable_key(true, 0, 0, 8, 127));
        assert!(!usable_key(true, 8, 'A' as u32, 8, 127)); // backspace
        assert!(!usable_key(true, 127, 'A' as u32, 8, 127)); // delete
        assert!(!usable_key(true, 0xD800, 0, 8, 127)); // a surrogate
        assert_eq!(mac_command_id(0), 0x4c59_0001);
        assert_eq!(mac_command_id(4), 0x4c59_0005);
        let menus: Vec<String> = ["File", "Edit", "Add", "Patterns", "View", "Options", "Tools", "Help"].iter().map(|s| s.to_string()).collect();
        assert_eq!(bar_menu_id(0, false, &menus), "File");
        assert_eq!(bar_menu_id(7, false, &menus), "Help");
        assert_eq!(bar_menu_id(7, true, &menus), "Window");
        assert_eq!(bar_menu_id(8, true, &menus), "Help");
        assert_eq!(bar_menu_id(99, false, &menus), "Help");
    }

    /// `usableKey`'s boundaries and the id counter: scalars up to 0x10FFFF, surrogates and 0 out, the text
    /// character wins over the code, and each new command gets the next id.
    #[test]
    fn mac_menu_key_boundaries_and_ids() {
        let (bs, del) = (8, 127);
        assert!(!usable_key(false, 65, 65, bs, del));
        for code in [0, -1, -100] {
            assert!(!usable_key(true, code, 0, bs, del));
        }
        assert!(!usable_key(true, bs, 65, bs, del));
        assert!(!usable_key(true, del, 65, bs, del));
        assert!(usable_key(true, 65, 65, bs, del));
        for (c, want) in [
            (0, true), // no text character: the key code (65) is used
            (1, true),
            (0xD7FF, true),
            (0xD800, false),
            (0xDFFF, false),
            (0xE000, true),
            (0x10FFFF, true),
            (0x110000, false),
        ] {
            assert_eq!(usable_key(true, 65, c, bs, del), want, "{c:x}");
        }
        // with no text character the key code is the character
        assert!(usable_key(true, 1, 0, bs, del));
        assert!(!usable_key(true, 0xD800, 0, bs, del));
        assert!(!usable_key(true, 0x110000, 0, bs, del));
        for n in 0..200 {
            assert_eq!(mac_command_id(n + 1), mac_command_id(n) + 1);
        }
        assert_eq!(mac_command_id(0), 0x4c59_0001);
    }

    /// `barMenuId`: a negative index is Help (JUCE's isPositiveAndBelow), Window needs no list, and the
    /// Window entry shifts everything after it by one.
    #[test]
    fn bar_menu_id_edges() {
        let menus: Vec<String> = ["File", "Edit", "Add", "Patterns", "View", "Options", "Tools", "Help"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        assert_eq!(bar_menu_id(-1, false, &menus), "Help");
        assert_eq!(bar_menu_id(-1, true, &menus), "Help");
        assert_eq!(bar_menu_id(0, true, &menus), "File");
        assert_eq!(bar_menu_id(6, true, &menus), "Tools");
        assert_eq!(bar_menu_id(7, true, &menus), "Window");
        assert_eq!(bar_menu_id(8, true, &menus), "Help");
        assert_eq!(bar_menu_id(7, false, &menus), "Help");
        assert_eq!(bar_menu_id(8, false, &menus), "Help");
        assert_eq!(bar_menu_id(7, true, &[]), "Window");
        assert_eq!(bar_menu_id(8, true, &[]), "Help");
        assert_eq!(bar_menu_id(0, false, &["Only".to_string()]), "Only");
        assert_eq!(bar_menu_id(1, false, &["Only".to_string()]), "Help");
    }

    /// Bounds smaller than the controls give empty rectangles, never negative ones.
    #[test]
    fn tiny_bounds_give_no_negative_rectangles() {
        for (w, h, ideal) in [(10, 10, 500), (1, 1, 0), (100, 50, 20), (840, 380, 500)] {
            let l = plugin_monitor_layout(Rect::new(0, 0, w, h), true, 12, ideal);
            for r in [
                l.find_label, l.find, l.plugins_only, l.reset, l.reset_on_play, l.freeze, l.total, l.note,
                l.dropout_line.unwrap(), l.viewport, l.table,
            ] {
                assert!(r.w >= 0 && r.h >= 0, "{r:?}");
            }
            assert_eq!(l.table.h, l.viewport.h.max(ideal));
        }
        let l = loop_starter_layout(Rect::new(0, 0, 10, 10), 3);
        assert_eq!(l.rows.len(), 3);
        for r in [l.genre, l.new_loop, l.dice, l.steps, l.send, l.info] {
            assert!(r.w >= 0 && r.h >= 0, "{r:?}");
        }
        for row in l.rows {
            for r in [row.name, row.category, row.dice, row.steps, row.locked] {
                assert!(r.w >= 0 && r.h >= 0, "{r:?}");
            }
        }
        let l = adr_layout(Rect::new(0, 0, 10, 10));
        for r in [
            l.rehearse, l.record, l.play, l.stop, l.pre_label, l.pre_box, l.post_label, l.post_box, l.beeps,
            l.streamer, l.punch, l.cycle, l.guide_label, l.guide_box, l.phones_label, l.phones_box, l.input_label,
            l.input_box, l.status, l.add, l.in_button, l.out_button, l.delete, l.import, l.export, l.table,
            l.character_editor, l.notes_editor, l.line_editor, l.use_take, l.circle_take, l.rate_take,
            l.rename_take, l.delete_take, l.align, l.comp_button, l.comp, l.takes,
        ] {
            assert!(r.w >= 0 && r.h >= 0, "{r:?}");
        }
    }
}
