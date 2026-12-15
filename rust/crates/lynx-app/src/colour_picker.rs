//! The pure half of `src/ui/ColourPicker.cpp`: the "Change color" submenu's items (the picker itself is
//! JUCE). Ported from `ui::colourMenu`.

use lynx_core::song::rackops::lynx_palette;

use crate::clip_grid_component::{MenuModel, MenuItem};

/// `themes::toHex`: "#RRGGBB", uppercase, the alpha ignored.
pub fn colour_hex(argb: u32) -> String {
    let digits = b"0123456789ABCDEF";
    let mut s = String::from("#");
    for shift in (0..=20).rev().step_by(4) {
        s.push(digits[((argb >> shift) & 0xf) as usize] as char);
    }
    s
}

/// The "Change color" submenu: Default, LYNX's palette, and Custom color….
/// `current`: the item's colour (0 = default). A custom colour is one that is neither 0 nor in the palette.
pub fn colour_menu_model(current: u32) -> MenuModel {
    let palette = lynx_palette();
    let mut items = vec![MenuItem::label("Default").checked(current == 0), MenuItem::separator()];
    for c in palette {
        items.push(MenuItem::label(colour_hex(c)).checked(current == c));
    }
    items.push(MenuItem::separator());
    let custom = current != 0 && !palette.contains(&current);
    items.push(MenuItem::label("Custom color...").checked(custom));
    MenuModel { items }
}

#[cfg(test)]
mod tests {
    use super::*;

    // The submenu's shape: Default, the 12 palette swatches (their hex names ticked), Custom color….
    #[test]
    fn colour_menu_items_tick_the_current_colour() {
        let m = colour_menu_model(0);
        assert_eq!(m.items[0].text, "Default");
        assert!(m.items[0].checked);
        assert!(m.items[1].separator);
        assert_eq!(m.items.iter().filter(|i| i.separator).count(), 2);
        assert_eq!(m.items.iter().filter(|i| !i.separator).count(), 14); // (Default + 12 + Custom)
        assert_eq!(m.items[2].text, "#D94A4F");
        assert!(!m.items[2].checked);
        assert!(!m.items.last().unwrap().checked);

        let c = lynx_palette()[3];
        let p = colour_menu_model(c);
        assert!(!p.items[0].checked);
        assert!(p.items.iter().any(|i| i.text == colour_hex(c) && i.checked));
        assert!(!p.items.last().unwrap().checked); // (a palette colour is not custom)

        let custom = colour_menu_model(0xff12_3456);
        assert!(custom.items.last().unwrap().checked);
        assert!(!custom.items.iter().any(|i| i.text == "#123456" && i.checked)); // (Custom carries it)
        assert_eq!(colour_hex(0xff12_3456), "#123456");
        assert_eq!(colour_hex(0x0012_3456), "#123456"); // (alpha ignored)
    }
}
