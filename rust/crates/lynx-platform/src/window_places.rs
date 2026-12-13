//! Port of the data rules of `src/ui/WindowPlaces.h`: the places of plugin and channel windows in a project, their
//! keys, the hidden-header set, and the place a window opens at. The JUCE `ComponentListener` and the window calls are
//! the host; the registry and the stored form are here.

use std::collections::{BTreeMap, BTreeSet};

/// An integer rectangle (JUCE's `Rectangle<int>`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self { x, y, w, h }
    }
    pub fn is_empty(&self) -> bool {
        self.w <= 0 || self.h <= 0
    }
    pub fn position(&self) -> (i32, i32) {
        (self.x, self.y)
    }
    pub fn with_position(&self, x: i32, y: i32) -> Self {
        Self { x, y, ..*self }
    }
    /// JUCE's `constrainedWithin`: keeps the size when it fits, else the area's, and moves it inside.
    pub fn constrained_within(&self, area: Rect) -> Self {
        let w = self.w.min(area.w);
        let h = self.h.min(area.h);
        Self { x: self.x.clamp(area.x, area.x + (area.w - w).max(0)), y: self.y.clamp(area.y, area.y + (area.h - h).max(0)), w, h }
    }
}

/// A window's remembered place.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Place {
    pub bounds: Rect,
    pub open: bool,
    pub docked: bool,
}

/// The place as a project stores it: a window place (with the optional "docked" mark) or a hidden header key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlaceRow {
    Place { key: String, bounds: Rect, open: bool, docked: bool },
    HeaderHidden(String),
}

/// The registry: window places by key, and the keys of hidden header strips.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WindowPlaces {
    pub places: BTreeMap<String, Place>,
    pub hidden_headers: BTreeSet<String>,
}

impl WindowPlaces {
    pub fn header_key(kind: &str, place_key: &str) -> String {
        if place_key.is_empty() { String::new() } else { format!("{kind}|{place_key}") }
    }

    pub fn channel_key(uid: u64, index: i32) -> String {
        if uid != 0 { format!("ch:{uid}") } else { format!("chi:{index}") }
    }

    pub fn slot_key(track: i32, slot: i32) -> String {
        format!("fx:{track}:{slot}")
    }

    pub fn header_hidden(&self, key: &str) -> bool {
        !key.is_empty() && self.hidden_headers.contains(key)
    }

    pub fn set_header_hidden(&mut self, key: &str, hidden: bool) {
        if key.is_empty() {
            return;
        }
        if hidden {
            self.hidden_headers.insert(key.to_owned());
        } else {
            self.hidden_headers.remove(key);
        }
    }

    /// [[key, x, y, w, h, open], ...] plus the docked mark, then [key, "headerHidden"] rows.
    pub fn to_rows(&self) -> Vec<PlaceRow> {
        let mut out = Vec::new();
        for (key, place) in &self.places {
            if !place.bounds.is_empty() {
                out.push(PlaceRow::Place { key: key.clone(), bounds: place.bounds, open: place.open, docked: place.docked });
            }
        }
        for key in &self.hidden_headers {
            out.push(PlaceRow::HeaderHidden(key.clone()));
        }
        out
    }

    /// Reads the stored rows; anything malformed is skipped (as the C++ var checks do). Clears first.
    pub fn from_rows(rows: &[PlaceRow]) -> Self {
        let mut out = Self::default();
        for row in rows {
            match row {
                PlaceRow::Place { key, bounds, open, docked } => {
                    out.places.insert(key.clone(), Place { bounds: *bounds, open: *open, docked: *docked });
                }
                PlaceRow::HeaderHidden(key) => {
                    out.hidden_headers.insert(key.clone());
                }
            }
        }
        out
    }

    /// The place a window opens at: a docked place is put back inside the dock (its own size stays); an undocked one
    /// is kept on the display. None: leave the window where the page put it.
    pub fn placement_for(&self, key: &str, window_bounds: Rect, dock: Option<Rect>, display_user_area: Option<Rect>) -> Option<Rect> {
        let place = self.places.get(key)?;
        if place.bounds.is_empty() {
            return None;
        }
        if let Some(dock) = dock {
            if !place.docked {
                return None;
            }
            let r = window_bounds.with_position(place.bounds.x, place.bounds.y);
            return Some(Rect::new(
                r.x.clamp(0, (dock.w - r.w).max(0)),
                r.y.clamp(0, (dock.h - r.h).max(0)),
                r.w,
                r.h,
            ));
        }
        if place.docked {
            return None;
        }
        Some(match display_user_area {
            Some(area) => place.bounds.constrained_within(area),
            None => place.bounds,
        })
    }

    /// Records what a window shows now: open state always, the bounds when it is on screen (in dock coordinates when
    /// docked).
    pub fn note(&mut self, key: &str, window_bounds: Rect, dock: Option<Rect>, visible_on_desktop: bool) -> Place {
        let mut place = *self.places.get(key).unwrap_or(&Place::default());
        place.open = visible_on_desktop;
        if let Some(dock) = dock {
            if !window_bounds.is_empty() {
                place.bounds = window_bounds;
                place.docked = true;
            }
            let _ = dock;
        } else if visible_on_desktop && !window_bounds.is_empty() {
            place.bounds = window_bounds;
            place.docked = false;
        }
        self.places.insert(key.to_owned(), place);
        place
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_and_hidden_headers() {
        assert_eq!(WindowPlaces::channel_key(7, 3), "ch:7");
        assert_eq!(WindowPlaces::channel_key(0, 3), "chi:3");
        assert_eq!(WindowPlaces::slot_key(1, 2), "fx:1:2");
        assert_eq!(WindowPlaces::header_key("fx", "fx:1:2"), "fx|fx:1:2");
        assert_eq!(WindowPlaces::header_key("fx", ""), "");
        let mut p = WindowPlaces::default();
        assert!(!p.header_hidden(""));
        p.set_header_hidden("a", true);
        p.set_header_hidden("", true);
        assert!(p.header_hidden("a") && !p.header_hidden("b"));
        p.set_header_hidden("a", false);
        assert!(!p.header_hidden("a"));
    }

    #[test]
    fn stored_rows_round_trip() {
        let mut p = WindowPlaces::default();
        p.places.insert("ch:1".into(), Place { bounds: Rect::new(10, 20, 300, 200), open: true, docked: false });
        p.places.insert("fx:1:0".into(), Place { bounds: Rect::new(1, 2, 30, 40), open: false, docked: true });
        p.places.insert("empty".into(), Place::default()); // not stored
        p.set_header_hidden("fx|fx:1:0", true);
        let rows = p.to_rows();
        assert_eq!(rows.len(), 3);
        let mut expected = p.clone();
        expected.places.remove("empty"); // an empty place is not stored
        assert_eq!(WindowPlaces::from_rows(&rows), expected);
        assert!(rows.contains(&PlaceRow::HeaderHidden("fx|fx:1:0".into())));
        assert_eq!(WindowPlaces::from_rows(&[]), WindowPlaces::default());
    }

    #[test]
    fn placement_rules() {
        let mut p = WindowPlaces::default();
        p.places.insert("w".into(), Place { bounds: Rect::new(500, 500, 100, 50), open: true, docked: false });
        // undocked: kept on the display
        assert_eq!(
            p.placement_for("w", Rect::new(0, 0, 100, 50), None, Some(Rect::new(0, 0, 1920, 1080))),
            Some(Rect::new(500, 500, 100, 50))
        );
        // ... moved inside a smaller display (size kept when it fits)
        assert_eq!(
            p.placement_for("w", Rect::new(0, 0, 100, 50), None, Some(Rect::new(0, 0, 300, 200))),
            Some(Rect::new(200, 150, 100, 50))
        );
        // a docked place is not used for an undocked window, nor an undocked place for a docked one
        assert_eq!(p.placement_for("w", Rect::new(0, 0, 100, 50), Some(Rect::new(0, 0, 400, 300)), None), None);
        p.places.insert("d".into(), Place { bounds: Rect::new(390, 290, 100, 50), open: true, docked: true });
        assert_eq!(
            p.placement_for("d", Rect::new(0, 0, 100, 50), Some(Rect::new(0, 0, 400, 300)), None),
            Some(Rect::new(300, 250, 100, 50))
        );
        assert_eq!(p.placement_for("d", Rect::new(0, 0, 100, 50), None, Some(Rect::new(0, 0, 900, 900))), None);
        assert_eq!(p.placement_for("missing", Rect::new(0, 0, 1, 1), None, None), None);
    }

    #[test]
    fn noting_a_window() {
        let mut p = WindowPlaces::default();
        let place = p.note("w", Rect::new(5, 6, 70, 80), None, true);
        assert_eq!(place, Place { bounds: Rect::new(5, 6, 70, 80), open: true, docked: false });
        // not on the desktop: open goes false, the bounds stay
        let place = p.note("w", Rect::new(9, 9, 9, 9), None, false);
        assert!(!place.open && place.bounds == Rect::new(5, 6, 70, 80));
        // docked: the dock coordinates are stored
        let place = p.note("w", Rect::new(1, 2, 30, 40), Some(Rect::new(0, 0, 100, 100)), true);
        assert!(place.docked && place.open && place.bounds == Rect::new(1, 2, 30, 40));
    }
}
