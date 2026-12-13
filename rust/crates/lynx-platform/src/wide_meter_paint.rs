//! Port of `core/MixerRows.h`'s `widemeter` and the layout decisions of `ui/WideMeterPaint.h`: the wide stereo meter's
//! scale, value text and the boxes and bands a paint fills. The final JUCE fills are the host's.

use std::sync::atomic::{AtomicBool, Ordering};

pub const WIDTH: i32 = 40;
pub const SCALE_FROM: i32 = 44;
pub const VALUE_FROM: i32 = 26;
pub const FLOOR_DB: f32 = -60.0;
pub const TOP_DB: f32 = 6.0;
/// REAPER's track meter marks: every 12 dB from -6.
pub const MARKS: [f32; 5] = [-6.0, -18.0, -30.0, -42.0, -54.0];

/// Settings › LYNX extras "Wide track meters with the dB scale", off by default.
pub static ON: AtomicBool = AtomicBool::new(false);

pub fn on() -> bool {
    ON.load(Ordering::Relaxed)
}

pub fn set_on(on: bool) {
    ON.store(on, Ordering::Relaxed);
}

/// A level (dBFS) as a 0..1 position on the bar.
pub fn position(db: f32) -> f32 {
    if !db.is_finite() {
        return 0.0;
    }
    ((db - FLOOR_DB) / (TOP_DB - FLOOR_DB)).clamp(0.0, 1.0)
}

pub fn gain_to_db(gain: f32) -> f32 {
    if gain > 1.0e-6 { 20.0 * gain.log10() } else { f32::NEG_INFINITY }
}

/// The peak value's text: one decimal ("-6.4"), "+0.3" over 0 dB, "-inf" for silence.
pub fn peak_text(gain: f32) -> String {
    let db = gain_to_db(gain);
    if !db.is_finite() || db <= -99.95 {
        return "-inf".to_owned();
    }
    let v = if db.abs() < 0.05 { 0.0 } else { db };
    if db > 0.05 {
        format!("+{v:.1}")
    } else {
        format!("{v:.1}")
    }
}

/// The highest peak since the last reset: it only rises until then.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PeakMax {
    pub gain: f32,
}

impl PeakMax {
    pub fn take(&mut self, g: f32) -> bool {
        if g <= self.gain {
            return false;
        }
        self.gain = g;
        true
    }
}

/// An integer rectangle.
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
    pub fn right(&self) -> i32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> i32 {
        self.y + self.h
    }
    pub fn is_empty(&self) -> bool {
        self.w <= 0 || self.h <= 0
    }
}

/// The value box of a meter drawn in `area` (None at that height); a press there resets the peak.
pub fn value_box(area: Rect) -> Option<Rect> {
    if area.h >= SCALE_FROM {
        return Some(Rect { h: 12, ..area });
    }
    if area.h + 4 >= VALUE_FROM {
        return Some(Rect { w: (area.w - 13).max(0), ..area });
    }
    None
}

/// Which band of the bar a dB range fills.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Band {
    Low,
    Mid,
    Clip,
}

/// One filled band of one side.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MeterBand {
    pub side: usize,
    pub y0: f32,
    pub y1: f32,
    pub band: Band,
}

/// The peak hold line of one side.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PeakLine {
    pub side: usize,
    pub y: f32,
}

/// The drawing decisions of one wide meter frame.
#[derive(Clone, Debug, PartialEq)]
pub struct MeterPaint {
    pub tall: bool,
    pub value_box: Option<Rect>,
    pub bars: Rect,
    pub side_width: i32,
    /// the dB marks drawn beside the bars
    pub marks: Vec<f32>,
    pub bands: Vec<MeterBand>,
    pub peaks: Vec<PeakLine>,
    pub text: String,
    pub text_box: Option<Rect>,
}

fn y_at(db: f32, bottom: f32, span: f32) -> f32 {
    bottom - position(db) * span
}

/// Everything `paintWideMeter` decides before its JUCE fills.
pub fn plan(area: Rect, level: [f32; 2], peak: [f32; 2], peak_max: f32) -> MeterPaint {
    let tall = area.h >= SCALE_FROM;
    let value_box = value_box(area);
    let mut bars = Rect::new(area.x + 1, area.y + 2, area.w - 2, area.h - 4);
    if tall {
        bars = Rect::new(bars.x + 14, bars.y + 13, bars.w - 14, bars.h - 13);
    } else {
        bars.x = bars.right() - 11;
        bars.w = 11;
    }
    let top = bars.y as f32;
    let bottom = bars.bottom() as f32;
    let span = bottom - top;
    let side_width = 1.max((bars.w - 1) / 2);
    let marks = if tall {
        MARKS.iter().copied().filter(|db| area.h >= 60 || (*db != -18.0 && *db != -42.0)).collect()
    } else {
        Vec::new()
    };
    let mut bands = Vec::new();
    let mut peaks = Vec::new();
    const BANDS: [(f32, f32, Band); 3] = [(-60.0, -18.0, Band::Low), (-18.0, -6.0, Band::Mid), (-6.0, 6.0, Band::Clip)];
    for side in 0..2 {
        let level_y = y_at(gain_to_db(level[side]), bottom, span);
        for (from, to, band) in BANDS {
            let y0 = level_y.max(y_at(to, bottom, span));
            let y1 = y_at(from, bottom, span);
            if y1 > y0 {
                bands.push(MeterBand { side, y0, y1, band });
            }
        }
        if peak[side] > 0.001 {
            peaks.push(PeakLine { side, y: y_at(gain_to_db(peak[side]), bottom, span).max(top) - 1.0 });
        }
    }
    MeterPaint {
        tall,
        value_box,
        bars,
        side_width,
        marks,
        bands,
        peaks,
        text: peak_text(peak_max),
        text_box: value_box,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // tests/PlaylistView190soTests.inc: the wide meter
    #[test]
    fn scale_and_peak_text() {
        assert!(position(-60.0).abs() < 1.0e-6);
        assert!((position(6.0) - 1.0).abs() < 1.0e-6);
        assert!((position(-27.0) - 0.5).abs() < 1.0e-6);
        assert_eq!(position(f32::NEG_INFINITY), 0.0);
        assert_eq!(position(12.0), 1.0);
        assert_eq!(peak_text(0.0), "-inf");
        assert_eq!(peak_text(1.0), "0.0");
        assert_eq!(peak_text(0.5), "-6.0");
        assert_eq!(peak_text(1.04), "+0.3");
        let mut m = PeakMax::default();
        assert!(m.take(0.5) && m.gain == 0.5);
        assert!(!m.take(0.4) && m.gain == 0.5);
        assert!(m.take(0.6) && m.gain == 0.6);
        let was = on();
        set_on(true);
        assert!(on());
        set_on(was);
    }

    #[test]
    fn value_box_and_layout() {
        assert_eq!(value_box(Rect::new(0, 0, 40, 100)), Some(Rect::new(0, 0, 40, 12)));
        assert_eq!(value_box(Rect::new(0, 0, 40, 30)), Some(Rect::new(0, 0, 27, 30)));
        assert_eq!(value_box(Rect::new(0, 0, 8, 30)), Some(Rect::new(0, 0, 0, 30)));
        assert_eq!(value_box(Rect::new(0, 0, 40, 20)), None);
        // a short row: the bars are the 11 px right strip
        let short = plan(Rect::new(2, 3, 40, 20), [0.0; 2], [0.0; 2], 0.0);
        assert!(!short.tall);
        assert_eq!(short.bars, Rect::new(30, 5, 11, 16));
        assert_eq!(short.side_width, 5);
        assert!(short.marks.is_empty());
        // a tall row: the scale column and top strip are taken
        let tall = plan(Rect::new(0, 0, 40, 100), [0.0; 2], [0.0; 2], 0.0);
        assert!(tall.tall);
        assert_eq!(tall.bars, Rect::new(15, 15, 24, 83));
        assert_eq!(tall.marks, MARKS.to_vec());
        // a 50 px row hides two marks
        let mid = plan(Rect::new(0, 0, 40, 50), [0.0; 2], [0.0; 2], 0.0);
        assert_eq!(mid.marks, vec![-6.0, -30.0, -54.0]);
    }

    #[test]
    fn meter_bands_follow_the_level() {
        // -60 dB fills nothing, 0 dB fills every band, and a peak adds its hold line
        let quiet = plan(Rect::new(0, 0, 40, 100), [0.0, 0.0], [0.0, 0.0], 0.0);
        assert!(quiet.bands.is_empty() && quiet.peaks.is_empty());
        let loud = plan(Rect::new(0, 0, 40, 100), [1.0, 1.0], [1.0, 0.0], 1.0);
        assert_eq!(loud.bands.len(), 6); // three bands per side
        assert_eq!(loud.bands.iter().filter(|b| b.band == Band::Clip).count(), 2);
        assert_eq!(loud.peaks.len(), 1);
        assert_eq!(loud.peaks[0].side, 0);
        assert_eq!(loud.text, "0.0");
        // yellow only above -18, red only above -6
        let mid = plan(Rect::new(0, 0, 40, 100), [0.5, 0.0], [0.0, 0.0], 0.5);
        let kinds: Vec<Band> = mid.bands.iter().filter(|b| b.side == 0).map(|b| b.band).collect();
        assert_eq!(kinds, vec![Band::Low, Band::Mid]);
    }
}
