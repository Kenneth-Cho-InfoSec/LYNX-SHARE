//! Port of `src/ui/MenuEditorPage.cpp`: the Customize › Menus page. It lists the menu box's menus (a main menu and its
//! submenus), the current menu's rows as they are built now with the user's order, hidden flags and colours, and applies
//! every edit at once to the [`Store`] (`lynx_platform::menu_custom`). Building the JUCE `PopupMenu` and the widgets is
//! host glue over [`MenuBuilder`] and [`Paint`].

use crate::render::{Paint, Rect};
use lynx_platform::menu_custom::{
    self as mc, arrange_all, colour_argb, is_user_separator, main_menus, context_menus, Live, Placed, Store,
};

pub const ROW_HEIGHT: i32 = 22;
pub const CHECK_WIDTH: i32 = 26;

/// One built menu: its live items in order, their shown texts, and each item's submenu when it has one.
#[derive(Clone, Debug, Default)]
pub struct MenuNode {
    pub live: Vec<Live>,
    pub texts: Vec<String>,
    pub submenus: Vec<Option<MenuNode>>,
}

impl MenuNode {
    /// The submenu under the live item whose key is `key`.
    pub fn submenu(&self, key: &str) -> Option<&MenuNode> {
        self.live.iter().position(|l| l.key == key).and_then(|i| self.submenus.get(i)).and_then(|s| s.as_ref())
    }
}

/// The host: a menu as it opens now (`buildMenu` in the C++).
pub trait MenuBuilder {
    fn build(&self, id: &str) -> MenuNode;
}

#[derive(Clone, Debug, Default)]
pub struct MenuRef {
    pub id: String,
    /// translated, indented for a submenu
    pub shown: String,
}

/// The button row's enabled / toggled state (`refreshButtons`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ButtonState {
    pub up: bool,
    pub down: bool,
    pub add_separator: bool,
    pub remove_separator: bool,
    pub shown: bool,
    pub shown_on: bool,
    pub colour: bool,
    pub colour_id: i32,
    pub reset: bool,
    pub reset_all: bool,
}

/// The page's rects (`resized`).
#[derive(Clone, Copy, Debug, Default)]
pub struct Layout {
    pub menu_label: Rect,
    pub menu_box: Rect,
    pub list: Rect,
    pub empty_note: Rect,
    pub up: Rect,
    pub down: Rect,
    pub shown_toggle: Rect,
    pub colour_label: Rect,
    pub colour_box: Rect,
    pub add_sep: Rect,
    pub remove_sep: Rect,
    pub reset: Rect,
    pub reset_all: Rect,
}

#[derive(Clone, Debug)]
pub struct MenuEditorPage {
    pub menus: Vec<MenuRef>,
    pub filled: bool,
    pub menu_id: String,
    pub rows: Vec<Placed>,
    /// by live index
    pub texts: Vec<String>,
    /// by live index
    pub is_submenu: Vec<bool>,
    pub selected: i32,
    pub store: Store,
    pub layout: Layout,
}

impl MenuEditorPage {
    pub fn new() -> Self {
        Self {
            menus: Vec::new(),
            filled: false,
            menu_id: String::new(),
            rows: Vec::new(),
            texts: Vec::new(),
            is_submenu: Vec::new(),
            selected: -1,
            store: Store::default(),
            layout: Layout::default(),
        }
    }

    pub fn new_with_store(store: Store) -> Self {
        Self { store, ..Self::new() }
    }

    pub fn menu_ids(&self) -> Vec<String> {
        self.menus.iter().map(|m| m.id.clone()).collect()
    }

    fn add_submenus(&mut self, node: &MenuNode, id: &str, depth: i32, builder: &dyn MenuBuilder) {
        if depth > 2 {
            return;
        }
        for (i, live) in node.live.iter().enumerate() {
            if let Some(sub) = node.submenus.get(i).and_then(|s| s.as_ref()) {
                if sub.live.is_empty() || live.header {
                    continue;
                }
                let sub_id = format!("{id} > {}", live.key);
                let shown = node.texts.get(i).cloned().unwrap_or_default();
                self.menus.push(MenuRef { id: sub_id.clone(), shown: format!("{}› {}", "      ".repeat(depth as usize), shown) });
                self.add_submenus(sub, &sub_id, depth + 1, builder);
            }
        }
    }

    /// `fillMenuBox`: the main menus, then the context menus and their submenus.
    pub fn fill_menu_box(&mut self, builder: &dyn MenuBuilder) {
        self.filled = true;
        self.menus.clear();
        for id in main_menus() {
            self.menus.push(MenuRef { id: (*id).into(), shown: (*id).into() });
            let node = builder.build(id);
            self.add_submenus(&node, id, 1, builder);
        }
        for id in context_menus() {
            self.menus.push(MenuRef { id: (*id).into(), shown: (*id).into() });
            let node = builder.build(id);
            self.add_submenus(&node, id, 1, builder);
        }
        let first = self.menu_id.clone();
        let id = if first.is_empty() { main_menus().first().copied().unwrap_or("File").to_string() } else { first };
        self.show_menu(&id, builder);
    }

    pub fn show_menu(&mut self, id: &str, builder: &dyn MenuBuilder) {
        if !self.filled {
            self.fill_menu_box(builder);
        }
        self.menu_id = id.into();
        self.selected = -1;
        self.reload(builder);
    }

    /// The menu box's selected index (1-based id) for the current menu.
    pub fn menu_box_id(&self) -> i32 {
        self.menus.iter().position(|m| m.id == self.menu_id).map_or(0, |i| i as i32 + 1)
    }

    /// `reload`: the current menu rebuilt, its rows from the store.
    pub fn reload(&mut self, builder: &dyn MenuBuilder) {
        self.rows.clear();
        self.texts.clear();
        self.is_submenu.clear();
        let top = self.menu_id.split(" > ").next().unwrap_or("").to_string();
        let mut node = builder.build(&top);
        let rest: Vec<&str> = self.menu_id.splitn(2, " > ").nth(1).map(|s| s.split(" > ").collect()).unwrap_or_default();
        for key in rest {
            node = match node.submenu(key) {
                Some(sub) => sub.clone(),
                None => break,
            };
        }
        self.texts = node.texts.clone();
        for (i, _) in node.live.iter().enumerate() {
            self.is_submenu.push(node.submenus.get(i).map(|s| s.is_some()).unwrap_or(false));
        }
        let menu = self.store.find(&self.menu_id);
        self.rows = arrange_all(&node.live, menu);
        if self.selected < 0 || self.selected as usize >= self.rows.len() {
            self.selected = if self.rows.is_empty() { -1 } else { 0 };
        }
    }

    /// `commit`: rows → the store.
    pub fn commit(&mut self) {
        let m = mc::menu_of(&self.rows);
        if m.is_empty() {
            self.store.menus.remove(&self.menu_id);
        } else {
            self.store.menus.insert(self.menu_id.clone(), m);
        }
    }

    pub fn row_text(&self, i: i32) -> String {
        let Some(r) = usize::try_from(i).ok().and_then(|i| self.rows.get(i)) else { return String::new() };
        if r.separator {
            return if is_user_separator(&r.key) { "Separator (yours)".into() } else { "Separator".into() };
        }
        let mut text = usize::try_from(r.live).ok().and_then(|i| self.texts.get(i)).cloned().unwrap_or_else(|| r.key.clone());
        if r.live >= 0 && (r.live as usize) < self.is_submenu.len() && self.is_submenu[r.live as usize] {
            text.push_str("  ›");
        }
        text
    }

    pub fn select_row(&mut self, i: i32) {
        self.selected = if i >= 0 && (i as usize) < self.rows.len() { i } else { -1 };
    }

    pub fn toggle_row(&mut self, i: i32) {
        let Some(r) = usize::try_from(i).ok().and_then(|i| self.rows.get_mut(i)) else { return };
        if is_user_separator(&r.key) {
            return; // removed, not hidden
        }
        r.hidden = !r.hidden;
        self.commit();
    }

    pub fn move_selected(&mut self, delta: i32) {
        if mc::move_row(&mut self.rows, self.selected, delta) {
            self.selected += delta;
            self.commit();
        }
    }

    pub fn add_separator_after_selected(&mut self) {
        if self.rows.is_empty() && !(self.selected >= 0 && self.selected < 1) {
            return;
        }
        self.selected = mc::add_separator(&mut self.rows, self.selected);
        self.commit();
    }

    pub fn remove_selected(&mut self) {
        if mc::remove_row(&mut self.rows, self.selected) {
            self.selected = self.selected.min(self.rows.len() as i32 - 1);
            self.commit();
        }
    }

    pub fn set_selected_colour(&mut self, colour: i32) {
        let Some(r) = usize::try_from(self.selected).ok().and_then(|i| self.rows.get_mut(i)) else { return };
        if r.separator || r.header || r.colour == colour {
            return;
        }
        r.colour = colour.clamp(0, mc::COLOUR_COUNT as i32 - 1);
        self.commit();
    }

    pub fn reset_menu(&mut self) {
        self.store.reset(&self.menu_id);
    }

    pub fn reset_all(&mut self) {
        self.store = Store::default();
    }

    pub fn refresh_buttons(&self) -> ButtonState {
        let r = usize::try_from(self.selected).ok().and_then(|i| self.rows.get(i));
        let any = r.is_some();
        ButtonState {
            up: any && self.selected > 0,
            down: any && self.selected + 1 < self.rows.len() as i32,
            add_separator: !self.rows.is_empty(),
            remove_separator: r.is_some_and(|r| is_user_separator(&r.key)),
            shown: r.is_some_and(|r| !is_user_separator(&r.key)),
            shown_on: r.is_some_and(|r| !r.hidden),
            colour: r.is_some_and(|r| !r.separator && !r.header),
            colour_id: r.map_or(1, |r| r.colour + 1),
            reset: self.store.touches(&self.menu_id),
            reset_all: !self.store.is_empty(),
        }
    }

    /// `keyPressed`: Alt+Up / Down move the item, Space shows / hides it.
    pub fn key_pressed(&mut self, key: Key) -> bool {
        match key {
            Key::AltUp => {
                self.move_selected(-1);
                true
            }
            Key::AltDown => {
                self.move_selected(1);
                true
            }
            Key::Space => {
                let s = self.selected;
                self.toggle_row(s);
                true
            }
            Key::Other => false,
        }
    }

    /// A click in the list: selects the row, and a click in the check box toggles it.
    pub fn list_clicked(&mut self, row: i32, x: i32) {
        self.select_row(row);
        if x < CHECK_WIDTH {
            self.toggle_row(row);
        }
    }

    /// A double click on a submenu's row opens that submenu.
    pub fn list_double_clicked(&mut self, row: i32) -> Option<String> {
        let r = usize::try_from(row).ok().and_then(|i| self.rows.get(i))?;
        if r.live >= 0 && (r.live as usize) < self.is_submenu.len() && self.is_submenu[r.live as usize] {
            let id = format!("{} > {}", self.menu_id, r.key);
            if self.menus.iter().any(|m| m.id == id) {
                return Some(id);
            }
        }
        None
    }

    pub fn resize(&mut self, width: i32, height: i32) {
        let mut r = Rect::new(0, 0, width, height);
        r.remove_from_top(40);
        let mut top = r.remove_from_top(30).reduced(0, 2);
        self.layout.menu_label = top.remove_from_left(70);
        self.layout.menu_box = Rect::new(top.x, top.y, top.w.min(360), top.h);
        r.remove_from_top(10);
        let mut side = r.remove_from_right(170);
        r.remove_from_right(12);
        self.layout.list = r;
        self.layout.empty_note = r.reduced(20, 20);
        self.layout.up = side.remove_from_top(28);
        side.remove_from_top(6);
        self.layout.down = side.remove_from_top(28);
        side.remove_from_top(8);
        self.layout.shown_toggle = side.remove_from_top(26);
        side.remove_from_top(4);
        self.layout.colour_label = side.remove_from_top(20);
        self.layout.colour_box = side.remove_from_top(28);
        side.remove_from_top(14);
        self.layout.add_sep = side.remove_from_top(28);
        side.remove_from_top(6);
        self.layout.remove_sep = side.remove_from_top(28);
        self.layout.reset_all = side.remove_from_bottom(28);
        side.remove_from_bottom(6);
        self.layout.reset = side.remove_from_bottom(28);
    }

    /// `paintListBoxItem`: one row's check box, colour and text (the actual glyphs are host glue).
    pub fn paint_row(&self, i: i32, p: &mut impl Paint, width: i32, height: i32, is_selected: bool, accent: u32, outline: u32, text_primary: u32, text_disabled: u32, border: u32, text_secondary: u32) {
        let Some(r) = usize::try_from(i).ok().and_then(|i| self.rows.get(i)) else { return };
        if is_selected {
            p.fill_rect(Rect::new(0, 0, width, height), accent & 0x2effffff);
        }
        let box_ = Rect::new(8, (height - 12) / 2, 12, 12);
        if !is_user_separator(&r.key) {
            p.stroke_rounded_rect(box_, 2.0, outline);
            if !r.hidden {
                p.fill_rounded_rect(box_.reduced(2, 2), 1.5, accent);
            }
        }
        let text = Rect::new(CHECK_WIDTH + 4, 0, width - CHECK_WIDTH - 10, height);
        if r.separator {
            p.fill_rect(Rect::new(text.x, height / 2, 40, 1), if r.hidden { border } else { text_disabled });
            p.draw_text(Rect::new(text.x + 48, 0, text.w - 48, height), &self.row_text(i), text_disabled, false);
            return;
        }
        let mut colour = if r.header { text_secondary } else if r.colour > 0 { colour_argb(r.colour) } else { text_primary };
        if r.hidden {
            colour = text_disabled;
        }
        p.draw_text(text, &self.row_text(i), colour, false);
        if r.hidden {
            p.draw_text(text, "hidden", text_disabled, false);
        }
    }
}

impl Default for MenuEditorPage {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    AltUp,
    AltDown,
    Space,
    Other,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::NullPaint;
    use lynx_platform::menu_custom::Entry;

    /// A builder with one main menu "File" (New, Export with a submenu, Save) and one context menu.
    struct TestBuilder;
    impl MenuBuilder for TestBuilder {
        fn build(&self, id: &str) -> MenuNode {
            let item = |key: &str| Live { key: key.into(), ..Live::default() };
            match id {
                "File" => MenuNode {
                    live: vec![item("new"), item("export"), Live { key: String::new(), separator: true, header: false }, item("save")],
                    texts: vec!["New".into(), "Export".into(), String::new(), "Save".into()],
                    submenus: vec![None, Some(MenuNode { live: vec![item("wav")], texts: vec!["WAV".into()], submenus: vec![None] }), None, None],
                },
                "File > export" => MenuNode { live: vec![item("wav")], texts: vec!["WAV".into()], submenus: vec![None] },
                _ => MenuNode { live: vec![item("first")], texts: vec!["First".into()], submenus: vec![None] },
            }
        }
    }

    #[test]
    fn fills_the_menu_box_with_submenus() {
        let mut page = MenuEditorPage::new();
        page.fill_menu_box(&TestBuilder);
        assert!(page.filled);
        assert_eq!(page.menus[0].id, "File");
        assert!(page.menus.iter().any(|m| m.id == "File > export"));
        assert_eq!(page.menu_id, "File");
        assert_eq!(page.menu_box_id(), 1);
        assert_eq!(page.rows.len(), 4, "the menu as built, the separator included");
        assert_eq!(page.selected, 0);
    }

    #[test]
    fn rows_follow_the_store_order_and_hidden_flags() {
        let mut store = Store::default();
        store.menus.insert(
            "File".into(),
            mc::Menu { ordered: true, entries: vec![Entry { key: "save".into(), hidden: true, colour: 2 }, Entry { key: "new".into(), hidden: false, colour: 0 }] },
        );
        let mut page = MenuEditorPage::new_with_store(store);
        page.fill_menu_box(&TestBuilder);
        assert_eq!(page.rows[0].key, "save");
        assert!(page.rows[0].hidden);
        assert_eq!(page.rows[1].key, "new");
        assert_eq!(page.row_text(1), "New");
        assert_eq!(page.row_text(0), "Save");
    }

    #[test]
    fn toggle_move_add_and_remove() {
        let mut page = MenuEditorPage::new();
        page.fill_menu_box(&TestBuilder);
        page.toggle_row(0);
        assert!(page.rows[0].hidden);
        assert!(page.store.find("File").unwrap().find("new").unwrap().hidden);
        page.move_selected(1);
        assert_eq!(page.selected, 1);
        assert_eq!(page.rows[0].key, "export");
        page.add_separator_after_selected();
        assert_eq!(page.selected, 2);
        assert!(is_user_separator(&page.rows[2].key));
        page.remove_selected();
        assert!(!page.rows.iter().any(|r| is_user_separator(&r.key)));
    }

    #[test]
    fn toggling_a_user_separator_does_nothing() {
        let mut page = MenuEditorPage::new();
        page.fill_menu_box(&TestBuilder);
        page.selected = 0;
        page.add_separator_after_selected();
        let sep = page.selected;
        let hidden = page.rows[sep as usize].hidden;
        page.toggle_row(sep);
        assert_eq!(page.rows[sep as usize].hidden, hidden);
    }

    #[test]
    fn colour_is_clamped_and_skips_separators() {
        let mut page = MenuEditorPage::new();
        page.fill_menu_box(&TestBuilder);
        page.set_selected_colour(99);
        assert_eq!(page.rows[0].colour, mc::COLOUR_COUNT as i32 - 1);
        page.selected = 2; // the built-in separator
        page.set_selected_colour(3);
        assert_eq!(page.rows[2].colour, 0);
    }

    #[test]
    fn buttons_follow_the_selection() {
        let mut page = MenuEditorPage::new();
        page.fill_menu_box(&TestBuilder);
        let b = page.refresh_buttons();
        assert!(!b.up && b.down);
        assert!(b.add_separator && b.shown && b.shown_on && b.colour);
        assert!(!b.remove_separator);
        page.selected = 3;
        assert!(page.refresh_buttons().up && !page.refresh_buttons().down);
    }

    #[test]
    fn keys_move_and_toggle() {
        let mut page = MenuEditorPage::new();
        page.fill_menu_box(&TestBuilder);
        assert!(page.key_pressed(Key::AltDown));
        assert_eq!(page.selected, 1);
        assert!(page.key_pressed(Key::Space));
        assert!(page.rows[1].hidden);
        assert!(!page.key_pressed(Key::Other));
    }

    #[test]
    fn reset_and_reset_all() {
        let mut page = MenuEditorPage::new();
        page.fill_menu_box(&TestBuilder);
        page.toggle_row(0);
        assert!(page.refresh_buttons().reset && page.refresh_buttons().reset_all);
        page.reset_menu();
        assert!(!page.refresh_buttons().reset);
        page.reset_all();
        assert!(!page.refresh_buttons().reset_all);
    }

    #[test]
    fn a_click_in_the_check_box_toggles() {
        let mut page = MenuEditorPage::new();
        page.fill_menu_box(&TestBuilder);
        page.list_clicked(1, 2);
        assert!(page.rows[1].hidden);
        page.list_clicked(1, CHECK_WIDTH + 2);
        assert!(page.rows[1].hidden, "the second click only selected");
    }

    #[test]
    fn double_click_opens_a_submenu() {
        let mut page = MenuEditorPage::new();
        page.fill_menu_box(&TestBuilder);
        assert_eq!(page.list_double_clicked(1), Some("File > export".into()));
        assert_eq!(page.list_double_clicked(0), None);
    }

    #[test]
    fn layout_puts_the_side_buttons_right() {
        let mut page = MenuEditorPage::new();
        page.resize(800, 600);
        assert_eq!(page.layout.list.right(), 800 - 170 - 12);
        assert!(page.layout.up.y < page.layout.down.y);
        assert!(page.layout.add_sep.y < page.layout.reset.y);
        assert_eq!(page.layout.reset_all.bottom(), 600);
    }

    #[test]
    fn row_paint_runs_headless() {
        let mut page = MenuEditorPage::new();
        page.fill_menu_box(&TestBuilder);
        page.paint_row(0, &mut NullPaint, 400, 22, true, 0xffff0000, 0xff888888, 0xffffffff, 0xff777777, 0xff444444, 0xffaaaaaa);
        page.paint_row(2, &mut NullPaint, 400, 22, false, 0xffff0000, 0xff888888, 0xffffffff, 0xff777777, 0xff444444, 0xffaaaaaa);
    }
}
