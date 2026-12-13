//! The Mixer rows section of the Playlist (LYNX): the geometry of its divider, rows, meter, M / S buttons and fader,
//! its drop target, and the drag laws of the divider, the rows' height and the fader. Port of the JUCE-free logic of
//! `src/ui/MixerRowsView.cpp`; its paint and the Playlist it sits in are host glue.

use crate::value_control::fader_spec;
use crate::window_places::Rect;

pub const DIVIDER_HEIGHT: i32 = 6;
pub const DEFAULT_ROW_HEIGHT: i32 = 48;
pub const MIN_ROW_HEIGHT: i32 = 24;
pub const MAX_ROW_HEIGHT: i32 = 96;
/// The wide meter's width in a track header.
pub const WIDE_METER_WIDTH: i32 = 10;

/// The saved choices of the section.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub at_top: bool,
    pub pinned: bool,
    pub row_height: i32,
    pub returns_shown: bool,
    pub master_shown: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self { at_top: false, pinned: true, row_height: DEFAULT_ROW_HEIGHT, returns_shown: true, master_shown: true }
    }
}

impl Settings {
    pub fn clamp_row_height(h: i32) -> i32 {
        h.clamp(MIN_ROW_HEIGHT, MAX_ROW_HEIGHT)
    }
}

/// What the section needs from the Playlist view around it.
#[derive(Clone, Copy, Debug, Default)]
pub struct View {
    pub width: i32,
    pub height: i32,
    pub header_width: i32,
    pub scroll_bar_size: i32,
    /// The part of the section in view (unpinned: it scrolls with the tracks) and how far its top lies above it.
    pub section: i32,
    pub offset: i32,
}

impl View {
    pub fn divider_height(&self) -> i32 {
        DIVIDER_HEIGHT
    }

    pub fn section_height(&self) -> i32 {
        if self.section > 0 { self.section } else { self.height }
    }

    pub fn rows_top(&self, settings: &Settings) -> i32 {
        if settings.at_top { 0 } else { DIVIDER_HEIGHT }
    }

    pub fn content_height(&self, settings: &Settings, rows: usize) -> i32 {
        DIVIDER_HEIGHT + rows as i32 * settings.row_height
    }

    pub fn divider_area(&self, settings: &Settings) -> Rect {
        if settings.at_top {
            Rect::new(0, self.section_height() - DIVIDER_HEIGHT, self.width, DIVIDER_HEIGHT)
        } else {
            Rect::new(0, 0, self.width, DIVIDER_HEIGHT)
        }
    }

    /// The rows share the section: 48 px each when they fit, down to 24.
    pub fn row_area(&self, settings: &Settings, rows: usize, r: i32) -> Rect {
        let n = rows.max(1) as i32;
        let h = ((self.section_height() - DIVIDER_HEIGHT) / n).clamp(MIN_ROW_HEIGHT.min(settings.row_height), settings.row_height);
        Rect::new(0, self.rows_top(settings) + r * h, self.width, h)
    }

    pub fn row_at(&self, settings: &Settings, rows: usize, y: i32) -> i32 {
        for r in 0..rows as i32 {
            let a = self.row_area(settings, rows, r);
            if y >= a.y && y < a.y + a.h {
                return r;
            }
        }
        -1
    }

    /// The insert under a point (the second value is always -1: no effect slot drags here).
    pub fn slot_drop_at(&self, settings: &Settings, rows: &[i32], local: (i32, i32)) -> (i32, i32) {
        let r = self.row_at(settings, rows.len(), local.1);
        (if r >= 0 && (r as usize) < rows.len() { rows[r as usize] } else { -1 }, -1)
    }

    pub fn meter_area(&self, settings: &Settings, rows: usize, r: i32) -> Rect {
        let row = self.row_area(settings, rows, r);
        Rect::new(self.header_width - WIDE_METER_WIDTH, row.y + 1, WIDE_METER_WIDTH - 1, row.h - 3)
    }

    pub fn mute_button(&self, settings: &Settings, rows: usize, r: i32) -> Rect {
        let row = self.row_area(settings, rows, r);
        Rect::new(6, row.y + 19.min(row.h / 2), 14, 13)
    }

    /// The Master has no solo.
    pub fn solo_button(&self, settings: &Settings, rows: &[i32], r: i32) -> Rect {
        if r < 0 || r as usize >= rows.len() || rows[r as usize] == 0 {
            return Rect::new(0, 0, 0, 0);
        }
        let m = self.mute_button(settings, rows.len(), r);
        Rect::new(m.x + 16, m.y, m.w, m.h)
    }

    pub fn fader_area(&self, settings: &Settings, rows: usize, r: i32) -> Rect {
        let row = self.row_area(settings, rows, r);
        if row.h < 40 {
            return Rect::new(0, 0, 0, 0);
        }
        Rect::new(6, row.y + row.h - 10, (self.header_width - WIDE_METER_WIDTH - 10).max(10), 5)
    }

    /// The fader's value for a pointer x in its area.
    pub fn fader_value(&self, settings: &Settings, rows: usize, r: i32, x: i32) -> f32 {
        let f = self.fader_area(settings, rows, r);
        (((x - f.x) as f32) / (f.w.max(1) as f32)).clamp(0.0, 1.0)
    }

    /// A wheel notch on a header: the volume step.
    pub fn wheel_step(delta_y: f32) -> f32 {
        if delta_y > 0.0 { 0.01 } else { -0.01 }
    }
}

/// A row's highest peak since its reset; `take` folds a new level in and says whether it changed.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Peak {
    pub gain: f32,
    changed: bool,
}

impl Peak {
    pub fn take(&mut self, now: f32) -> bool {
        self.changed = false;
        if now > self.gain {
            self.gain = now;
            self.changed = true;
        }
        self.changed
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

/// The volume's text on a row's fader.
pub fn volume_text(volume: f32) -> String {
    fader_spec("Volume", 0.0).text(volume as f64)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view() -> View {
        View { width: 400, height: 300, header_width: 200, scroll_bar_size: 12, section: 200, offset: 0 }
    }

    #[test]
    fn divider_and_row_areas() {
        let s = Settings::default();
        let v = view();
        assert_eq!(v.divider_area(&s), Rect::new(0, 0, 400, 6));
        let top = Settings { at_top: true, ..s };
        assert_eq!(v.divider_area(&top), Rect::new(0, 194, 400, 6));
        assert_eq!(v.content_height(&s, 2), 6 + 96);
        assert_eq!(v.rows_top(&s), 6);
        assert_eq!(v.rows_top(&top), 0);
        assert_eq!(v.row_area(&s, 2, 0), Rect::new(0, 6, 400, 48));
        assert_eq!(v.row_area(&s, 2, 1), Rect::new(0, 54, 400, 48));
    }

    #[test]
    fn rows_shrink_to_fit_down_to_24() {
        let s = Settings::default();
        let v = View { section: 6 + 5 * 30, ..view() };
        assert_eq!(v.row_area(&s, 5, 0).h, 30);
        let tight = View { section: 6 + 5 * 10, ..view() };
        assert_eq!(tight.row_area(&s, 5, 0).h, 24);
    }

    #[test]
    fn hit_areas_and_drop() {
        let s = Settings::default();
        let v = view();
        let rows = [0, 2];
        assert_eq!(v.row_at(&s, 2, 10), 0);
        assert_eq!(v.row_at(&s, 2, 60), 1);
        assert_eq!(v.row_at(&s, 2, 200), -1);
        assert_eq!(v.slot_drop_at(&s, &rows, (100, 60)), (2, -1));
        assert_eq!(v.slot_drop_at(&s, &rows, (100, 200)), (-1, -1));
        assert_eq!(v.meter_area(&s, 2, 0), Rect::new(190, 7, 9, 45));
        assert_eq!(v.mute_button(&s, 2, 0), Rect::new(6, 25, 14, 13));
        assert_eq!(v.solo_button(&s, &rows, 0), Rect::new(0, 0, 0, 0)); // the Master
        assert_eq!(v.solo_button(&s, &rows, 1), Rect::new(22, 73, 14, 13));
        assert_eq!(v.fader_area(&s, 2, 0), Rect::new(6, 44, 180, 5));
        assert_eq!(v.fader_value(&s, 2, 0, 6 + 90), 0.5);
    }

    #[test]
    fn peaks_hold_the_maximum_until_taken() {
        let mut p = Peak::default();
        assert!(p.take(0.5));
        assert!(!p.take(0.3));
        assert_eq!(p.gain, 0.5);
        p.reset();
        assert_eq!(p.gain, 0.0);
    }

    #[test]
    fn row_height_is_clamped_and_volume_has_its_text() {
        assert_eq!(Settings::clamp_row_height(5), MIN_ROW_HEIGHT);
        assert_eq!(Settings::clamp_row_height(500), MAX_ROW_HEIGHT);
        assert_eq!(Settings::clamp_row_height(72), 72);
        assert_eq!(View::wheel_step(1.0), 0.01);
        assert_eq!(View::wheel_step(-1.0), -0.01);
        assert!(volume_text(0.8).ends_with("dB"));
    }
}
