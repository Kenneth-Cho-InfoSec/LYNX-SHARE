//! Port of the pure logic of `src/ui/MixerComponent.h`: the strip geometry constants, the VCA / Current
//! pseudo strips, the extras' heights, the EQ control codes, the insert-list choice and the title bar's widths.
//! The `MixerStrips` / `MixerComponent` behaviour (hit testing, fader drag, layout) is `MixerComponent.cpp`,
//! ported in `lynx-ui-b`; the JUCE widgets stay the host.

use lynx_platform::mixer_layout::{Layout, Spec};
use lynx_platform::strip_inserts::{self, Geometry};

/// A hidden strip's layout x (the C++ `hiddenX`).
pub const HIDDEN_X: i32 = -100_000;
/// The Current track's pseudo strip index (the C++ `currentStrip`).
pub const CURRENT_STRIP: i32 = -1000;
/// A folded group's tab width.
pub const FOLD_TAB_WIDTH: i32 = 20;
/// The gap between the dock blocks and around a separator.
pub const DOCK_GAP: i32 = 14;
pub const SEPARATOR_GAP: i32 = 8;
/// The loudness panel's width.
pub const LOUDNESS_WIDTH: i32 = 58;
/// The correlation bar's and the peak value box's rows under a meter.
pub const CORRELATION_ROW_HEIGHT: i32 = 6;
pub const PEAK_ROW_HEIGHT: i32 = 13;
/// The route arrow's row at the strip's foot.
pub const ARROW_ROW_HEIGHT: i32 = 14;
/// FL's icon row: one icon a row.
pub const ICON_PITCH: i32 = 18;
pub const ICON_ROWS: i32 = 3;
/// The EQ control codes (`eqParamBase - band * 3 - what`, `eqPointBase - band`).
pub const EQ_PARAM_BASE: i32 = -100;
pub const EQ_POINT_BASE: i32 = -200;
/// The mixer title bar's parts.
pub const MIXER_LAYOUT_BOX_WIDTH: i32 = 112;
pub const MIXER_SWITCH_CHIPS_WIDTH: i32 = 46;
pub const TITLE_ADD_WIDTH: i32 = 26;

/// A VCA strip's pseudo track index (`vcaStrip (i)`).
pub fn vca_strip(i: i32) -> i32 {
    -2 - i
}

/// The VCA index of a pseudo strip, `None` for a real track (the C++ `railStrip <= vcaStrip (0)` test).
pub fn vca_index(strip: i32) -> Option<i32> {
    if strip <= vca_strip(0) { Some(-2 - strip) } else { None }
}

/// The extras under the read-out: the correlation bar and the peak value box.
pub fn extras_height(show_correlation: bool, show_peak_values: bool) -> i32 {
    (if show_correlation { CORRELATION_ROW_HEIGHT } else { 0 }) + (if show_peak_values { PEAK_ROW_HEIGHT } else { 0 })
}

/// An EQ knob code (a band's gain, frequency or width).
pub fn is_eq_param(p: i32) -> bool {
    p <= EQ_PARAM_BASE && p > EQ_PARAM_BASE - 9
}

/// An EQ graph handle code (dragging a band in the graph).
pub fn is_eq_point(p: i32) -> bool {
    p <= EQ_POINT_BASE && p > EQ_POINT_BASE - 3
}

/// FL's Extra large list shows while the LYNX view is off (the C++ `flInsertList`).
pub fn fl_insert_list(layout: Layout, show_strip_inserts: bool) -> bool {
    strip_inserts::fl_list_shown(layout, show_strip_inserts)
}

/// The row metrics of that list.
pub fn inserts_geometry(layout: Layout, show_strip_inserts: bool) -> Geometry {
    if fl_insert_list(layout, show_strip_inserts) { strip_inserts::FL_EXTRA_LARGE } else { strip_inserts::LYNX_VIEW }
}

/// A strip's width: the Master and the Current track are the Master's, a folded group's tab is narrow.
pub fn strip_width_of(spec: &Spec, track: i32, fold_tab: bool) -> i32 {
    if track == 0 || track == CURRENT_STRIP {
        spec.master_width
    } else if fold_tab {
        FOLD_TAB_WIDTH
    } else {
        spec.strip_width
    }
}

/// Whether `track` is a folded group's tab, from the strips' fold choices (one bool per track).
pub fn is_fold_tab(fold_tab: &[bool], track: i32) -> bool {
    track > 0 && (track as usize) < fold_tab.len() && fold_tab[track as usize]
}

/// The title bar tools' width: FL's "+", the layout box and the S / M chips.
pub fn title_tools_width() -> i32 {
    TITLE_ADD_WIDTH + MIXER_SWITCH_CHIPS_WIDTH + MIXER_LAYOUT_BOX_WIDTH
}


/// One item of the mixer layout drop-down (FL's order, round 168h).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LayoutMenuItem {
    pub layout: Layout,
    /// The layout's display name (the C++ shows `tr(nameOf(l))`).
    pub name: &'static str,
    pub selected: bool,
    pub separator_after: bool,
}

/// The mixer layout menu items in order, with `current` ticked (the C++ `MixerLayoutBox::menu`).
pub fn layout_menu_items(current: Layout) -> Vec<LayoutMenuItem> {
    use lynx_platform::mixer_layout::LAYOUTS;
    LAYOUTS
        .iter()
        .map(|&l| LayoutMenuItem { layout: l, name: l.name(), selected: l == current, separator_after: l.separator_after() })
        .collect()
}

/// The look of a mixer title-bar S / M chip (round 190qh).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChipLook {
    /// Nothing to clear or restore: the chip is not drawn.
    Hidden,
    /// An insert is soloed / muted: the chip is lit.
    Lit,
    /// The last solos / mutes can be restored: the chip is outlined.
    Restore,
}

/// A chip's look from the track state: lit while any is active, else restore when a memory can be restored.
pub fn chip_look(any_active: bool, can_restore: bool) -> ChipLook {
    if any_active { ChipLook::Lit } else if can_restore { ChipLook::Restore } else { ChipLook::Hidden }
}

/// The S (left, `solo = true`) or M (right) chip bounds inside the title-bar chips area.
pub fn chip_bounds(area: lynx_platform::window_places::Rect, solo: bool) -> lynx_platform::window_places::Rect {
    let r = crate::geom::reduced(area, 2, 4);
    let w = (r.w - 4) / 2;
    if solo { crate::geom::remove_from_left(r, w) } else { crate::geom::remove_from_right(r, w) }
}
/// The level a track's meter shows now, 0..1 (`levels` is per track * 2, left then right).
pub fn shown_level(levels: &[f32], track: i32, side: i32) -> f32 {
    if track < 0 || !(0..=1).contains(&side) {
        return 0.0;
    }
    let i = (track * 2 + side) as usize;
    levels.get(i).copied().unwrap_or(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use lynx_platform::mixer_layout;

    #[test]
    fn vca_pseudo_strips() {
        assert_eq!(vca_strip(0), -2);
        assert_eq!(vca_strip(3), -5);
        assert_eq!(vca_index(-2), Some(0));
        assert_eq!(vca_index(-5), Some(3));
        assert_eq!(vca_index(-1), None); // a real strip
        assert_eq!(vca_index(4), None);
    }

    #[test]
    fn extras_heights() {
        assert_eq!(extras_height(false, false), 0);
        assert_eq!(extras_height(true, false), 6);
        assert_eq!(extras_height(false, true), 13);
        assert_eq!(extras_height(true, true), 19);
    }

    #[test]
    fn eq_codes() {
        assert!(is_eq_param(-100) && is_eq_param(-108));
        assert!(!is_eq_param(-99) && !is_eq_param(-109));
        assert!(is_eq_point(-200) && is_eq_point(-202));
        assert!(!is_eq_point(-199) && !is_eq_point(-203));
    }

    #[test]
    fn strip_widths_follow_the_layout_and_the_fold_tabs() {
        let spec = mixer_layout::spec_of(mixer_layout::Layout::Wide);
        assert_eq!(strip_width_of(&spec, 0, false), spec.master_width);
        assert_eq!(strip_width_of(&spec, CURRENT_STRIP, false), spec.master_width);
        assert_eq!(strip_width_of(&spec, 3, false), spec.strip_width);
        assert_eq!(strip_width_of(&spec, 3, true), FOLD_TAB_WIDTH);
    }

    #[test]
    fn fold_tabs_are_only_real_strips() {
        let tabs = [false, false, true];
        assert!(!is_fold_tab(&tabs, 0));
        assert!(is_fold_tab(&tabs, 2));
        assert!(!is_fold_tab(&tabs, 3)); // past the end
        assert!(!is_fold_tab(&tabs, -1));
    }

    #[test]
    fn the_insert_list_is_fls_only_in_extra_large() {
        assert!(!fl_insert_list(mixer_layout::Layout::Wide, false));
        assert!(fl_insert_list(mixer_layout::Layout::ExtraLarge, false));
        assert!(!fl_insert_list(mixer_layout::Layout::ExtraLarge, true)); // the LYNX view is on
        assert_eq!(inserts_geometry(mixer_layout::Layout::ExtraLarge, false).row_height, 23);
        assert_eq!(inserts_geometry(mixer_layout::Layout::Wide, false).row_height, 13);
    }

    #[test]
    fn title_widths_and_shown_levels() {
        assert_eq!(title_tools_width(), 26 + 46 + 112);
        let levels = [0.25, 0.5, 1.0, 0.0];
        assert_eq!(shown_level(&levels, 0, 0), 0.25);
        assert_eq!(shown_level(&levels, 0, 1), 0.5);
        assert_eq!(shown_level(&levels, 1, 0), 1.0);
        assert_eq!(shown_level(&levels, 1, 1), 0.0);
        assert_eq!(shown_level(&levels, 2, 0), 0.0); // not measured
        assert_eq!(shown_level(&levels, -1, 0), 0.0);
        assert_eq!(shown_level(&levels, 0, 2), 0.0); // no such side
    }

    #[test]
    fn layout_menu_lists_every_layout_in_order_and_ticks_the_current() {
        let items = layout_menu_items(Layout::Wide3);
        let layouts: Vec<_> = items.iter().map(|i| i.layout).collect();
        assert_eq!(layouts, lynx_platform::mixer_layout::LAYOUTS.to_vec());
        assert_eq!(items.len(), 8);
        for it in &items {
            assert_eq!(it.name, it.layout.name());
            assert_eq!(it.selected, it.layout == Layout::Wide3);
            assert_eq!(it.separator_after, it.layout.separator_after());
        }
        // Separators follow the two "alt" layouts, nowhere else.
        let seps: Vec<_> = items.iter().filter(|i| i.separator_after).map(|i| i.layout).collect();
        assert_eq!(seps, vec![Layout::CompactAlt, Layout::WideAlt]);
    }

    #[test]
    fn switch_chip_look_is_lit_restore_or_hidden() {
        assert_eq!(chip_look(true, false), ChipLook::Lit);
        assert_eq!(chip_look(true, true), ChipLook::Lit); // active wins over restore
        assert_eq!(chip_look(false, true), ChipLook::Restore);
        assert_eq!(chip_look(false, false), ChipLook::Hidden);
    }

    #[test]
    fn switch_chip_bounds_split_the_title_area() {
        let area = lynx_platform::window_places::Rect::new(0, 0, MIXER_SWITCH_CHIPS_WIDTH, 24);
        let s = chip_bounds(area, true);
        let m = chip_bounds(area, false);
        // Both sit inside the reduced area.
        let inner = crate::geom::reduced(area, 2, 4);
        assert!(s.x >= inner.x && crate::geom::right(s) <= crate::geom::right(inner));
        assert!(m.x >= inner.x && crate::geom::right(m) <= crate::geom::right(inner));
        // Same size, same row, a 4 px gap between them, S on the left.
        assert_eq!(s.h, inner.h);
        assert_eq!(s.y, inner.y);
        assert_eq!(s.w, m.w);
        assert_eq!(s.h, m.h);
        assert_eq!(m.x - crate::geom::right(s), 4);
        assert!(s.x < m.x);
        // The exact geometry for the real 46 px title-bar width.
        assert_eq!(s, lynx_platform::window_places::Rect::new(2, 4, 19, 16));
        assert_eq!(m, lynx_platform::window_places::Rect::new(25, 4, 19, 16));
    }
}
