//! Live's clip-editor grid (`core/LiveGrid.h`): the adaptive and fixed steps, the Ctrl+1 / Ctrl+2
//! density changes and the value text. No JUCE.
//!
//! The C++ test `dv190hr_live_grid_steps_and_keys` is reproduced below.

use lynx_core::song::meter::PPQ;

/// The adaptive grid's densities, widest first, as the smallest on-screen distance between two
/// grid lines.
pub const DENSITY_COUNT: usize = 5;
pub const DENSITY_PIXELS: [i32; DENSITY_COUNT] = [80, 40, 20, 10, 5];
pub const MEDIUM_DENSITY: usize = 2;

pub fn density_name(d: i32) -> &'static str {
    const NAMES: [&str; DENSITY_COUNT] = ["Widest", "Wide", "Medium", "Narrow", "Narrowest"];
    NAMES[d.clamp(0, DENSITY_COUNT as i32 - 1) as usize]
}

/// A fixed grid value as numerator / denominator of a whole note.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fraction {
    pub num: i32,
    pub den: i32,
}

pub const FIXED_COUNT: usize = 9;
pub const FIXED_VALUES: [Fraction; FIXED_COUNT] = [
    Fraction { num: 8, den: 1 },
    Fraction { num: 4, den: 1 },
    Fraction { num: 2, den: 1 },
    Fraction { num: 1, den: 1 },
    Fraction { num: 1, den: 2 },
    Fraction { num: 1, den: 4 },
    Fraction { num: 1, den: 8 },
    Fraction { num: 1, den: 16 },
    Fraction { num: 1, den: 32 },
];
pub const DEFAULT_FIXED: usize = 7; // 1/16

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Grid {
    pub fixed: bool,
    pub density: i32,
    pub fixed_index: usize,
    pub triplet: bool,
    pub snap: bool,
}

impl Default for Grid {
    fn default() -> Self {
        Self { fixed: false, density: MEDIUM_DENSITY as i32, fixed_index: DEFAULT_FIXED, triplet: false, snap: true }
    }
}

/// Ticks of a fixed value (a "bar" here is a whole note).
pub fn fraction_ticks(f: Fraction) -> i64 {
    4 * PPQ * f.num as i64 / f.den.max(1) as i64
}

/// The note fractions an adaptive grid picks from, longest first: 8 whole notes … 1/64.
pub fn adaptive_ticks(pixels_per_tick: f64, density: i32, triplet: bool) -> i64 {
    let min_pixels = DENSITY_PIXELS[density.clamp(0, DENSITY_COUNT as i32 - 1) as usize] as f64;
    let mut step = 4 * PPQ * 8;
    let smallest = 4 * PPQ / 64;
    while step / 2 >= smallest && (step / 2) as f64 * if triplet { 2.0 / 3.0 } else { 1.0 } * pixels_per_tick >= min_pixels {
        step /= 2;
    }
    if triplet { (step * 2 / 3).max(1) } else { step }
}

/// The grid's step in ticks at a zoom of `pixels_per_tick`.
pub fn step_ticks(g: &Grid, pixels_per_tick: f64) -> i64 {
    if !g.fixed {
        return adaptive_ticks(pixels_per_tick, g.density, g.triplet);
    }
    let t = fraction_ticks(FIXED_VALUES[g.fixed_index.min(FIXED_COUNT - 1)]);
    if g.triplet { (t * 2 / 3).max(1) } else { t }
}

/// Ctrl+1 (narrower): one step. False at the end.
pub fn narrower(g: &mut Grid) -> bool {
    if g.fixed {
        if g.fixed_index >= FIXED_COUNT - 1 {
            return false;
        }
        g.fixed_index += 1;
        return true;
    }
    if g.density >= DENSITY_COUNT as i32 - 1 {
        return false;
    }
    g.density += 1;
    true
}

/// Ctrl+2 (wider): one step. False at the end.
pub fn wider(g: &mut Grid) -> bool {
    if g.fixed {
        if g.fixed_index == 0 {
            return false;
        }
        g.fixed_index -= 1;
        return true;
    }
    if g.density <= 0 {
        return false;
    }
    g.density -= 1;
    true
}

/// The grid as the editor's value shows it: `"1/16"`, `"1/8T"`, `"1 Bar"`, `"2 Bars"`.
pub fn step_text(ticks: i64, triplet: bool) -> String {
    let whole = 4 * PPQ;
    let plain = if triplet { ticks * 3 / 2 } else { ticks };
    let mut text = if plain >= whole && plain % whole == 0 {
        format!("{} {}", plain / whole, if plain == whole { "Bar" } else { "Bars" })
    } else if plain > 0 && whole % plain == 0 {
        format!("1/{}", whole / plain)
    } else {
        return format!("{ticks} ticks");
    };
    if triplet {
        text.push('T');
    }
    text
}

/// Live's `.als` Grid element to [`Grid`] (`GridIntervalPixel` to the nearest density).
#[allow(clippy::too_many_arguments)]
pub fn from_live(fixed_num: i32, fixed_den: i32, interval_pixel: i32, ntoles: i32, snap: bool, fixed: bool) -> Grid {
    let mut g = Grid { fixed, snap, triplet: ntoles == 3, fixed_index: DEFAULT_FIXED, ..Grid::default() };
    for (i, f) in FIXED_VALUES.iter().enumerate() {
        if f.num as i64 * fixed_den.max(1) as i64 == fixed_num as i64 * f.den as i64 {
            g.fixed_index = i;
        }
    }
    let mut best = MEDIUM_DENSITY;
    for d in 0..DENSITY_COUNT {
        if (DENSITY_PIXELS[d] - interval_pixel).abs() < (DENSITY_PIXELS[best] - interval_pixel).abs() {
            best = d;
        }
    }
    g.density = best as i32;
    g
}

#[cfg(test)]
mod tests {
    use super::*;

    // `tests/DetailView190hrTests.inc`: dv190hr_live_grid_steps_and_keys
    #[test]
    fn live_grid_steps_and_keys() {
        let mut g = Grid::default(); // adaptive, Medium, 1/16, snap on
        assert!(!g.fixed && g.density == MEDIUM_DENSITY as i32 && g.fixed_index == DEFAULT_FIXED && g.snap && !g.triplet);
        g.fixed = true;
        assert_eq!(step_ticks(&g, 0.1), PPQ / 4);
        assert_eq!(step_text(step_ticks(&g, 0.1), false), "1/16");
        g.triplet = true;
        assert_eq!(step_ticks(&g, 0.1), PPQ / 6);
        assert_eq!(step_text(step_ticks(&g, 0.1), true), "1/16T");
        g.triplet = false;
        assert!(narrower(&mut g) && g.fixed_index == 8 && !narrower(&mut g)); // 1/32 is the narrowest fixed value
        while wider(&mut g) {}
        assert_eq!(g.fixed_index, 0);
        assert_eq!(step_text(step_ticks(&g, 0.1), false), "8 Bars");
        // adaptive: the finest step whose lines stay `densityPixels` apart
        let mut a = Grid::default();
        let ppt = 20.0 / (PPQ / 4) as f64;
        assert_eq!(step_ticks(&a, ppt), PPQ / 4);
        assert!(narrower(&mut a) && step_ticks(&a, ppt) == PPQ / 8);
        assert!(wider(&mut a) && wider(&mut a) && step_ticks(&a, ppt) == PPQ / 2);
        assert_eq!(step_text(4 * PPQ, false), "1 Bar");
        assert_eq!(step_text(8 * PPQ, false), "2 Bars");
        // .als Grid: 1/8 fixed triplet, 10 px
        let f = from_live(1, 8, 10, 3, false, true);
        assert!(f.fixed && f.triplet && !f.snap && f.fixed_index == 6 && f.density == 3);
        // 1/16 at 20 px is Medium; 8 whole notes at 80 px is the widest density and largest fixed value
        let m = from_live(1, 16, 20, 1, true, false);
        assert_eq!((m.fixed_index, m.density), (DEFAULT_FIXED, MEDIUM_DENSITY as i32));
        let w = from_live(8, 1, 80, 1, true, true);
        assert_eq!((w.fixed_index, w.density), (0, 0));
    }

    #[test]
    fn density_names_and_ticks() {
        assert_eq!(DENSITY_PIXELS, [80, 40, 20, 10, 5]);
        assert_eq!(density_name(0), "Widest");
        assert_eq!(density_name(1), "Wide");
        assert_eq!(density_name(2), "Medium");
        assert_eq!(density_name(3), "Narrow");
        assert_eq!(density_name(4), "Narrowest");
        assert_eq!(density_name(-1), "Widest");
        assert_eq!(density_name(9), "Narrowest");
        assert_eq!(
            FIXED_VALUES,
            [
                Fraction { num: 8, den: 1 },
                Fraction { num: 4, den: 1 },
                Fraction { num: 2, den: 1 },
                Fraction { num: 1, den: 1 },
                Fraction { num: 1, den: 2 },
                Fraction { num: 1, den: 4 },
                Fraction { num: 1, den: 8 },
                Fraction { num: 1, den: 16 },
                Fraction { num: 1, den: 32 },
            ]
        );
        assert_eq!(fraction_ticks(Fraction { num: 1, den: 16 }), PPQ / 4);
        assert_eq!(fraction_ticks(Fraction { num: 1, den: 0 }), 4 * PPQ); // den.max(1)
        assert_eq!(step_text(3 * PPQ / 2, false), format!("{} ticks", 3 * PPQ / 2));
        assert_eq!(step_text(PPQ / 6, true), "1/16T");
    }
}
