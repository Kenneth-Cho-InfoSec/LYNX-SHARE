//! Port of the pure part of `src/ui/PictureCheck.h`: a picture's black share and mean, the difference of two pictures,
//! and the verdict on a cached picture against the straight paint. The JUCE image drawing is the host.

/// The picture's statistics.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Stats {
    /// share of pixels that are 0, 0, 0
    pub black: f64,
    /// mean of the three channels, 0..255
    pub mean: f64,
}

/// A plain image: RGB pixels, row major.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RgbImage {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<[u8; 3]>,
}

impl RgbImage {
    pub fn new(width: usize, height: usize, fill: [u8; 3]) -> Self {
        Self { width, height, pixels: vec![fill; width * height] }
    }

    pub fn at(&self, x: usize, y: usize) -> [u8; 3] {
        self.pixels[y * self.width + x]
    }

    pub fn set(&mut self, x: usize, y: usize, c: [u8; 3]) {
        self.pixels[y * self.width + x] = c;
    }
}

pub fn stats_of(image: &RgbImage) -> Stats {
    if image.width == 0 || image.height == 0 {
        return Stats::default();
    }
    let mut black = 0i64;
    let mut sum = 0i64;
    for p in &image.pixels {
        let v = p[0] as i64 + p[1] as i64 + p[2] as i64;
        if v == 0 {
            black += 1;
        }
        sum += v;
    }
    let pixels = (image.width * image.height) as f64;
    Stats { black: black as f64 / pixels, mean: sum as f64 / (3.0 * pixels) }
}

/// Mean absolute difference per channel, 0..255 (255 for pictures that do not match).
pub fn difference(a: &RgbImage, b: &RgbImage) -> f64 {
    if a.width != b.width || a.height != b.height || a.width == 0 || a.height == 0 {
        return 255.0;
    }
    let mut sum = 0i64;
    for (pa, pb) in a.pixels.iter().zip(&b.pixels) {
        sum += (pa[0] as i32 - pb[0] as i32).abs() as i64 + (pa[1] as i32 - pb[1] as i32).abs() as i64 + (pa[2] as i32 - pb[2] as i32).abs() as i64;
    }
    sum as f64 / (3.0 * (a.width * a.height) as f64)
}

/// The picture may not be black on over 5 % more of its pixels than the reference.
pub const MAX_BLACK_EXCESS: f64 = 0.05;
/// Two renderers' anti-aliasing and the overlays stay far below this.
pub const MAX_DIFFERENCE: f64 = 12.0;

pub fn picture_ok(via_picture: &Stats, straight: &Stats, mean_difference: f64) -> bool {
    via_picture.black <= straight.black + MAX_BLACK_EXCESS && mean_difference <= MAX_DIFFERENCE
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stats_and_difference() {
        let mut a = RgbImage::new(2, 2, [0, 0, 0]);
        assert_eq!(stats_of(&a), Stats { black: 1.0, mean: 0.0 });
        a.set(0, 0, [255, 255, 255]);
        let s = stats_of(&a);
        assert!((s.black - 0.75).abs() < 1e-9);
        assert!((s.mean - 63.75).abs() < 1e-9);
        let b = RgbImage::new(2, 2, [0, 0, 0]);
        assert!((difference(&a, &b) - 63.75).abs() < 1e-9);
        assert_eq!(difference(&a, &RgbImage::new(3, 2, [0, 0, 0])), 255.0);
        assert_eq!(difference(&RgbImage::default(), &RgbImage::default()), 255.0);
        assert_eq!(stats_of(&RgbImage::default()), Stats::default());
        // the verdict
        let straight = Stats { black: 0.10, mean: 100.0 };
        assert!(picture_ok(&Stats { black: 0.15, mean: 100.0 }, &straight, 0.0));
        assert!(!picture_ok(&Stats { black: 0.16, mean: 100.0 }, &straight, 0.0));
        assert!(!picture_ok(&Stats { black: 0.10, mean: 100.0 }, &straight, 12.1));
        assert!(picture_ok(&Stats { black: 0.10, mean: 100.0 }, &straight, 12.0));
    }
}
