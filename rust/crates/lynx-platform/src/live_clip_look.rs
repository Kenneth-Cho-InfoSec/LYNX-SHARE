//! Port of the pure look state of `src/ui/LiveClipLook.h`: Live 12's clip-view colours, the kept-colour swap that turns
//! them on and back exactly, the per-widget assignments, and a section header's layout. Painting is the host.

use crate::window_places::Rect;
use std::collections::BTreeMap;

/// A small button's fill (Set, ÷2, ×2, Reverse, Edit).
pub const PILL: u32 = 0xff242424;
/// A field's / pill's 1 px rim.
pub const RIM: u32 = 0xff111111;
/// A section header, and the editor's shown tab.
pub const HEADER: u32 = 0xff464646;
pub const TEXT: u32 = 0xffb5b5b5;
pub const ON: u32 = 0xffffad56;
pub const INK: u32 = 0xff070707;
pub const ROW: i32 = 13;
pub const HEADER_HEIGHT: i32 = 17;
pub const COLUMN_WIDTH: i32 = 170;

/// The widget colour slots the style touches.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ColourRole {
    ButtonFill,
    ButtonOn,
    TextOff,
    TextOn,
    ComboBackground,
    ComboText,
    ComboOutline,
    EditorBackground,
    EditorText,
    EditorOutline,
    LabelText,
    SliderText,
    SliderOutline,
    SliderBackground,
}

/// The widget kinds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WidgetKind {
    Toggle,
    TextButton,
    ComboBox,
    TextEditor,
    Label,
    Slider,
}

/// Live's colours on a widget (on) or LYNX's back (off: nothing to assign, the kept colours are restored).
pub fn live_assignments(kind: WidgetKind, on: bool) -> Vec<(ColourRole, u32)> {
    if !on {
        return Vec::new();
    }
    use ColourRole::*;
    match kind {
        WidgetKind::Toggle => Vec::new(), // its look and feel changes, no colours
        WidgetKind::TextButton => vec![(ButtonFill, PILL), (ButtonOn, ON), (TextOff, TEXT), (TextOn, INK)],
        WidgetKind::ComboBox => vec![(ComboBackground, 0xff1e1e1e), (ComboText, TEXT), (ComboOutline, RIM)],
        WidgetKind::TextEditor => vec![(EditorBackground, 0xff1e1e1e), (EditorText, TEXT), (EditorOutline, RIM)],
        WidgetKind::Label => vec![(LabelText, TEXT)],
        WidgetKind::Slider => vec![(SliderText, TEXT), (SliderOutline, 0x00000000), (SliderBackground, 0x00000000)],
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kept {
    WasUnset,
    Was(u32),
}

/// One widget's saved colours: swap(role, current, live, on) is `swapColour`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KeptColours {
    kept: BTreeMap<ColourRole, Kept>,
}

impl KeptColours {
    /// Sets `role` to `live` when on (remembering `current`), else gives the remembered colour back. Returns the
    /// colour now in effect (None: unset).
    pub fn swap(&mut self, role: ColourRole, current: Option<u32>, live: u32, on: bool) -> Option<u32> {
        if on {
            if !self.kept.contains_key(&role) {
                self.kept.insert(role, current.map_or(Kept::WasUnset, Kept::Was));
            }
            return Some(live);
        }
        match self.kept.remove(&role) {
            None => current,
            Some(Kept::WasUnset) => None,
            Some(Kept::Was(c)) => Some(c),
        }
    }

    pub fn len(&self) -> usize {
        self.kept.len()
    }

    pub fn is_empty(&self) -> bool {
        self.kept.is_empty()
    }
}

/// The layout of a section header: the icon's x and centre line, the title area, and the fold triangle's points.
#[derive(Clone, Debug, PartialEq)]
pub struct HeaderLayout {
    pub icon_x: f32,
    pub centre_y: f32,
    pub title: Rect,
    pub triangle: Vec<(f32, f32)>,
}

pub fn header_layout(r: Rect, open: bool) -> HeaderLayout {
    let cy = r.y as f32 + r.h as f32 / 2.0;
    let tx = r.x as f32 + r.w as f32 - 15.0;
    let triangle = if open {
        vec![(tx, cy - 2.5), (tx + 6.0, cy - 2.5), (tx + 3.0, cy + 2.5)]
    } else {
        vec![(tx + 5.0, cy - 3.0), (tx + 5.0, cy + 3.0), (tx, cy)]
    };
    HeaderLayout {
        icon_x: r.x as f32 + 6.0,
        centre_y: cy,
        title: Rect::new(r.x + 19, r.y, (r.w - 19 - 20).max(0), r.h),
        triangle,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens() {
        assert_eq!((PILL, RIM, HEADER), (0xff242424, 0xff111111, 0xff464646));
        assert_eq!((ROW, HEADER_HEIGHT, COLUMN_WIDTH), (13, 17, 170));
    }

    #[test]
    fn assignments_when_on_only() {
        assert_eq!(live_assignments(WidgetKind::Label, true), vec![(ColourRole::LabelText, TEXT)]);
        assert!(live_assignments(WidgetKind::Label, false).is_empty());
        assert!(live_assignments(WidgetKind::Toggle, true).is_empty());
        assert_eq!(live_assignments(WidgetKind::TextButton, true).len(), 4);
        assert_eq!(live_assignments(WidgetKind::ComboBox, true)[0], (ColourRole::ComboBackground, 0xff1e1e1e));
        assert_eq!(live_assignments(WidgetKind::Slider, true).len(), 3);
    }

    #[test]
    fn kept_colours_swap_and_restore() {
        let mut k = KeptColours::default();
        assert_eq!(k.swap(ColourRole::LabelText, Some(1), 2, true), Some(2));
        assert_eq!(k.len(), 1);
        assert_eq!(k.swap(ColourRole::LabelText, Some(2), 2, true), Some(2)); // already kept: no overwrite
        assert_eq!(k.swap(ColourRole::LabelText, Some(2), 2, false), Some(1));
        assert!(k.is_empty());
        // unset comes back unset
        assert_eq!(k.swap(ColourRole::EditorText, None, 2, true), Some(2));
        assert_eq!(k.swap(ColourRole::EditorText, Some(2), 2, false), None);
        // a role not kept and off keeps the current colour
        assert_eq!(k.swap(ColourRole::ComboText, Some(9), 2, false), Some(9));
    }

    #[test]
    fn header_layout_data() {
        let r = Rect::new(10, 20, 200, 17);
        let open = header_layout(r, true);
        assert_eq!(open.icon_x, 16.0);
        assert_eq!(open.centre_y, 28.5);
        assert_eq!(open.title, Rect::new(29, 20, 161, 17));
        assert_eq!(open.triangle, vec![(195.0, 26.0), (201.0, 26.0), (198.0, 31.0)]);
        let folded = header_layout(r, false);
        assert_eq!(folded.triangle, vec![(200.0, 25.5), (200.0, 31.5), (195.0, 28.5)]);
        // a narrow header does not make a negative title
        assert_eq!(header_layout(Rect::new(0, 0, 10, 17), true).title.w, 0);
    }
}
