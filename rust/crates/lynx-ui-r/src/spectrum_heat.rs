//! Parametric EQ 2's spectrum heatmap. Port of `src/core/SpectrumHeat.h`
//! (round 166f, issue #16): every frequency column lit by its long-term level,
//! through a cold to hot ramp. LYNX's own colour ramp and averaging; no JUCE.

pub const FLOOR_DB: f64 = -96.0;
pub const TOP_DB: f64 = 0.0; // the analyser's range (FL's scope: -96 dB over 96 dB)

/// 0..1 for a level in dB (sine peak = 0 dB).
pub fn heat01(db: f64) -> f64 {
    if !db.is_finite() {
        return 0.0;
    }
    ((db - FLOOR_DB) / (TOP_DB - FLOOR_DB)).clamp(0.0, 1.0)
}

/// The column's level tilted by `dbPerOctave` around `pivotHz` (music falls
/// about 4.5 dB per octave, so the tilt evens it out).
pub fn tilt_at(hz: f64, db_per_octave: f64, pivot_hz: f64) -> f64 {
    if hz > 0.0 { db_per_octave * (hz / pivot_hz).log2() } else { 0.0 }
}

pub fn tilt(hz: f64) -> f64 {
    tilt_at(hz, 4.5, 1000.0)
}

/// A level placed 0..1 over `rangeDb` below the loudest column.
pub fn relative01_with_range(db: f64, loudest_db: f64, range_db: f64) -> f64 {
    if !db.is_finite() || !loudest_db.is_finite() || db < -190.0 {
        return 0.0;
    }
    (1.0 + (db - loudest_db) / range_db).clamp(0.0, 1.0)
}

pub fn relative01(db: f64, loudest_db: f64) -> f64 {
    relative01_with_range(db, loudest_db, 48.0)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

/// LYNX's cold to hot ramp: near black, indigo, violet, wine, crimson, orange, pale gold.
pub fn colour(h: f64) -> Rgb {
    struct Stop {
        at: f64,
        r: f64,
        g: f64,
        b: f64,
    }
    const STOPS: [Stop; 7] = [
        Stop { at: 0.00, r: 6.0, g: 5.0, b: 12.0 },
        Stop { at: 0.30, r: 22.0, g: 14.0, b: 48.0 },
        Stop { at: 0.50, r: 58.0, g: 20.0, b: 78.0 },
        Stop { at: 0.66, r: 118.0, g: 22.0, b: 74.0 },
        Stop { at: 0.80, r: 200.0, g: 38.0, b: 44.0 },
        Stop { at: 0.92, r: 244.0, g: 122.0, b: 40.0 },
        Stop { at: 1.00, r: 255.0, g: 218.0, b: 128.0 },
    ];
    let h = h.clamp(0.0, 1.0);
    for i in 1..STOPS.len() {
        if h <= STOPS[i].at {
            let a = &STOPS[i - 1];
            let b = &STOPS[i];
            let t = (h - a.at) / (b.at - a.at);
            let mix = |x: f64, y: f64| (x + (y - x) * t).round() as u8;
            return Rgb { r: mix(a.r, b.r), g: mix(a.g, b.g), b: mix(a.b, b.b) };
        }
    }
    Rgb { r: 255, g: 218, b: 128 }
}

/// The heat a column keeps: the power average over about `seconds` (frames at `fps`), in dB.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Average {
    pub power: f64,
}

impl Average {
    pub fn add(&mut self, db: f64, fps: f64, seconds: f64) {
        let p = 10.0f64.powf(db.clamp(-200.0, 60.0) / 10.0);
        let a = 1.0 - (-1.0 / (fps * seconds).max(1e-3)).exp();
        self.power += a * (p - self.power);
        if !(self.power > 1e-30) {
            self.power = 0.0;
        }
    }

    pub fn db(&self) -> f64 {
        if self.power > 0.0 { 10.0 * self.power.log10() } else { -200.0 }
    }
}

/// FL's Options > Heatmap > Heatmap position.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Position {
    #[default]
    Full,
    Top,
    Bottom,
}

/// The strength of the heat at height `y01` (0 = top of the graph, 1 = bottom):
/// Full everywhere; Top from the top, fading out by the middle; Bottom the same
/// from the bottom.
pub fn strength(p: Position, y01: f64) -> f64 {
    let y01 = y01.clamp(0.0, 1.0);
    if p == Position::Full {
        return 1.0;
    }
    let d = if p == Position::Top { y01 } else { 1.0 - y01 };
    (1.0 - d / 0.6).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    // tests/Eq166fTests.inc: eq166f_peq2_heatmap_colours_follow_the_level
    #[test]
    fn heatmap_colours_follow_the_level() {
        assert_eq!(heat01(-96.0), 0.0);
        assert_eq!(heat01(0.0), 1.0);
        assert!((heat01(-48.0) - 0.5).abs() < 1.0e-12);
        assert_eq!(heat01(-200.0), 0.0);
        // hotter = brighter and redder: the ramp's brightness and its red rise with the level
        let (mut last_sum, mut last_red) = (-1i32, -1i32);
        let mut h = 0.0;
        while h <= 1.0001 {
            let c = colour(h);
            let sum = c.r as i32 + c.g as i32 + c.b as i32;
            assert!(sum >= last_sum && c.r as i32 >= last_red);
            last_sum = sum;
            last_red = c.r as i32;
            h += 0.05;
        }
        // cold end is blue-violet (more blue than red), hot end orange-gold (red > green > blue)
        assert!(colour(0.3).b > colour(0.3).r);
        assert!(colour(0.95).r > colour(0.95).g && colour(0.95).g > colour(0.95).b);
        // a band's boost / cut moves its region's heat: +6 dB hotter, -6 dB colder
        let (mut flat, mut boosted, mut cut) = (Average::default(), Average::default(), Average::default());
        for _ in 0..300 {
            flat.add(-30.0, 30.0, 1.0);
            boosted.add(-24.0, 30.0, 1.0);
            cut.add(-36.0, 30.0, 1.0);
        }
        assert!((flat.db() + 30.0).abs() < 0.01 && (boosted.db() + 24.0).abs() < 0.01);
        assert!(heat01(boosted.db()) > heat01(flat.db()) && heat01(cut.db()) < heat01(flat.db()));
        // the colouring is relative to the loudest column
        assert!((relative01(-40.0, -20.0) - (1.0 - 20.0 / 48.0)).abs() < 1.0e-12);
        assert_eq!(relative01(-20.0, -20.0), 1.0);
        assert_eq!(relative01(-200.0, -20.0), 0.0);
        assert_eq!(relative01(-90.0, -20.0), 0.0);
        assert!((relative01(-28.0, -10.0) - relative01(-40.0, -10.0) - 12.0 / 48.0).abs() < 1.0e-12);
        // the tilt evens out music's slope
        assert_eq!(tilt(1000.0), 0.0);
        assert!((tilt(2000.0) - 4.5).abs() < 1.0e-12);
        assert!((tilt(500.0) + 4.5).abs() < 1.0e-12);
        // the average follows slowly (about a second): one loud frame doesn't light the column
        let mut a = Average::default();
        for _ in 0..60 {
            a.add(-60.0, 30.0, 1.0);
        }
        a.add(0.0, 30.0, 1.0);
        assert!(a.db() < -14.0);
        // position: Full everywhere; Top / Bottom fade out before the middle
        assert_eq!(strength(Position::Full, 0.9), 1.0);
        assert_eq!(strength(Position::Top, 0.0), 1.0);
        assert_eq!(strength(Position::Top, 0.7), 0.0);
        assert_eq!(strength(Position::Bottom, 1.0), 1.0);
        assert_eq!(strength(Position::Bottom, 0.2), 0.0);
        assert_eq!(strength(Position::Top, 0.3), 0.5);
    }
}
