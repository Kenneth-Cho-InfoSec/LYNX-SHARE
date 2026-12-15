//! Port of the JUCE-free logic of `src/ui/PluginThumbs.{h,cpp}`: FL's picture budget, the cache
//! file name of a plugin key, the shrink size and the editor picture's content area. Drawing,
//! capturing and the background process are host glue.

use crate::png::Image;

/// FL's picture budget: half the editor, at most 258 × 128.
pub const PICTURE_SCALE: f32 = 0.5;
pub const MAX_WIDTH: i32 = 258;
pub const MAX_HEIGHT: i32 = 128;

/// `key` → a picture file name: a slug of the key plus an FNV-1a hash of the whole key, so two
/// plugins whose names fold to the same slug still differ. "lynx:fx:Facet EQ" → "fx-facet-eq-ecf78b01.png".
pub fn file_name_for(key: &str) -> String {
    let mut text = key.to_owned();
    for (prefix, short) in [("lynx:gen:", "gen-"), ("lynx:fx:", "fx-")] {
        if let Some(rest) = text.strip_prefix(prefix) {
            text = format!("{short}{rest}");
            break;
        }
    }
    let mut slug: String = text
        .to_ascii_lowercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == ' ')
        .collect();
    slug = slug.replace(' ', "-");
    slug.truncate(48);

    // FNV-1a of the whole key, over its bytes
    let mut h: u32 = 2166136261;
    for b in key.bytes() {
        h = (h ^ b as u32).wrapping_mul(16777619);
    }
    format!("{slug}-{h:08x}.png")
}

/// The size a picture is kept at: `pictureScale` (per display pixel) and FL's budget, never enlarged.
pub fn shrink_size(width: i32, height: i32, pixels_per_unit: f32) -> (i32, i32) {
    if width <= 0 || height <= 0 {
        return (0, 0);
    }
    let scale = (PICTURE_SCALE as f64 / pixels_per_unit.max(0.01) as f64)
        .min(MAX_WIDTH as f64 / width as f64)
        .min(MAX_HEIGHT as f64 / height as f64);
    if scale >= 1.0 {
        return (width, height);
    }
    (
        ((width as f64 * scale).round() as i32).max(1),
        ((height as f64 * scale).round() as i32).max(1),
    )
}

/// How many halvings happen before the last resize (a box filter keeps fine lines).
pub fn halvings(width: i32, height: i32, target_width: i32, target_height: i32) -> u32 {
    let (mut w, mut h, mut n) = (width, height, 0);
    while w >= target_width * 2 && h >= target_height * 2 {
        w /= 2;
        h /= 2;
        n += 1;
    }
    n
}

/// The version folder of LYNX's own pictures ("1.0.34-r5"): the version's digits, letters and dots,
/// then the drawing rule's revision.
pub fn native_folder_name(version: &str) -> String {
    let kept: String = version
        .chars()
        .filter(|c| c.is_ascii_digit() || *c == '.' || *c == '-' || c.is_ascii_lowercase())
        .collect();
    format!("{kept}-r5")
}

/// The picture of `key` in `folder` (it may not exist yet).
pub fn file_for(folder: &str, key: &str) -> String {
    let folder = folder.trim_end_matches(['/', '\\']);
    if folder.is_empty() {
        return file_name_for(key);
    }
    format!("{folder}/{}", file_name_for(key))
}

/// A short sung-like phrase for the Newtone / Newtime / Edison demo pictures: a voice's
/// harmonics, vibrato and a glide into each note, with gaps between them. `rate` is the sample
/// rate; the C++ writes it to `demo-voice.wav`, which is host glue here.
pub fn demo_voice(rate: f64) -> Vec<f32> {
    use std::f64::consts::TAU;
    if rate <= 0.0 {
        return Vec::new();
    }
    const STEPS: [i32; 10] = [0, 4, 7, 9, 7, 4, 2, 5, 4, 0];
    const NOTE_LENGTH: f64 = 0.34;
    const GAP_LENGTH: f64 = 0.06;
    let total = (rate * (NOTE_LENGTH + GAP_LENGTH) * STEPS.len() as f64) as i32 + rate as i32 / 4;
    if total <= 0 {
        return Vec::new();
    }
    let mut out = vec![0.0f32; total as usize];
    let mut phase = 0.0f64;
    let mut freq = 220.0f64;
    let n = (rate * NOTE_LENGTH) as i32;
    for (k, step) in STEPS.iter().enumerate() {
        let start = (rate * (NOTE_LENGTH + GAP_LENGTH) * k as f64) as i32;
        let target = 220.0 * 2f64.powf((*step as f64 + 3.0) / 12.0);
        for i in 0..n {
            let at = start + i;
            if at >= total {
                break;
            }
            let t = i as f64 / rate;
            freq += (target - freq) * 0.0015; // the glide
            let f = freq * (1.0 + 0.012 * (TAU * 5.5 * t).sin() * (1.0f64).min(t * 4.0));
            phase += TAU * f / rate;
            let mut v = 0.0;
            for h in 1..=10 {
                v += (phase * h as f64).sin() / (h as f64 * if h < 4 { 1.0 } else { 1.6 });
            }
            let env = (1.0f64).min(t / 0.03) * (1.0f64).min((NOTE_LENGTH - t) / 0.05);
            out[at as usize] = (0.28 * v * env * (0.8 + 0.2 * (k as f64 * 1.7).sin())) as f32;
        }
    }
    out
}

/// A rectangle `(x, y, w, h)`; empty when `w` or `h` is not positive.
pub type Area = (i32, i32, i32, i32);

fn bounds(img: &Image) -> Area {
    (0, 0, img.width.max(0), img.height.max(0))
}

fn intersection(a: Area, b: Area) -> Area {
    let x0 = a.0.max(b.0);
    let y0 = a.1.max(b.1);
    let x1 = (a.0 + a.2).min(b.0 + b.2);
    let y1 = (a.1 + a.3).min(b.1 + b.3);
    (x0, y0, (x1 - x0).max(0), (y1 - y0).max(0))
}

fn expanded(a: Area, by: i32) -> Area {
    (a.0 - by, a.1 - by, a.2 + by * 2, a.3 + by * 2)
}

/// The editor's drawn part: the frame around it is often wider than its controls, so the borders
/// of the background's own colour are cut, keeping a small margin. A very tall editor keeps its
/// top part, at most 1.3 × its width; `full` (a whole-editor picture) keeps the height whole.
pub fn content_area(image: &Image, full: bool) -> Area {
    let whole = bounds(image);
    let (w, h) = (whole.2, whole.3);
    if w <= 0 || h <= 0 {
        return whole;
    }
    let bg = image.pixel(3.min(w - 1), 3.min(h - 1));
    let differs = |x: i32, y: i32| {
        let c = image.pixel(x, y);
        (c[0] as i32 - bg[0] as i32).abs()
            + (c[1] as i32 - bg[1] as i32).abs()
            + (c[2] as i32 - bg[2] as i32).abs()
            > 24
    };
    let (mut left, mut right, mut top, mut bottom) = (w, -1, h, -1);
    let mut y = 0;
    while y < h {
        let mut x = 0;
        while x < w {
            if differs(x, y) {
                left = left.min(x);
                right = right.max(x);
                top = top.min(y);
                bottom = bottom.max(y);
            }
            x += 2;
        }
        y += 2;
    }
    if right < left || bottom < top {
        return whole;
    }
    let mut area = intersection(expanded((left, top, right + 2 - left, bottom + 2 - top), 10), whole);
    if area.2 < w / 4 || area.3 < h / 6 {
        // a stray mark: keep it whole
        area = whole;
    }
    if !full && area.3 > area.2 * 13 / 10 {
        area.3 = area.2 * 13 / 10;
    }
    area
}

/// `area` of `image` as a picture of its own (pixels outside it are transparent).
pub fn cropped(image: &Image, area: Area) -> Image {
    let (w, h) = (area.2.max(0), area.3.max(0));
    if image.width <= 0 || image.height <= 0 {
        return image.clone();
    }
    let mut out = Image { width: w, height: h, rgba: vec![0; (w * h * 4) as usize] };
    let clip = intersection(area, bounds(image));
    for y in 0..clip.3 {
        for x in 0..clip.2 {
            let src = image.pixel(clip.0 + x, clip.1 + y);
            let dst = ((y * w + x) * 4) as usize;
            out.rgba[dst..dst + 4].copy_from_slice(&src);
        }
    }
    out
}

/// The picture cut to the editor's drawn part.
pub fn trim_to_content(image: &Image) -> Image {
    if image.width <= 0 || image.height <= 0 {
        return image.clone();
    }
    cropped(image, content_area(image, false))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_names_are_slugs_plus_a_hash() {
        assert_eq!(file_name_for("lynx:fx:Facet EQ"), "fx-facet-eq-ecf78b01.png");
        assert_eq!(file_name_for("lynx:gen:Sakura"), "gen-sakura-a1ea2057.png");
        // the hash of the whole key keeps same-slug keys apart
        assert_ne!(file_name_for("a b"), file_name_for("A B"));
        assert!(file_name_for("a b").starts_with("a-b-"));
        // long names are cut to 48 characters of slug
        let long = file_name_for(&"x".repeat(100));
        assert_eq!(long.len(), 48 + 1 + 8 + 4);
        // the extension is stripped from the slug characters ('.' is not kept)
        assert!(file_name_for("VST3-Surge XT-1a2b3c4d").starts_with("vst3-surge-xt-1a2b3c4d-"));
    }

    #[test]
    fn pictures_shrink_to_the_budget() {
        assert_eq!(shrink_size(1000, 400, 1.0), (258, 103));
        assert_eq!(shrink_size(100, 50, 1.0), (50, 25));
        assert_eq!(shrink_size(100, 50, 2.0), (25, 13));
        assert_eq!(shrink_size(100, 50, 0.5), (100, 50)); // never enlarged
        assert_eq!(shrink_size(0, 50, 1.0), (0, 0));
        assert_eq!(shrink_size(1000, 400, 0.0), shrink_size(1000, 400, 0.01));
    }

    #[test]
    fn halving_stops_near_the_target() {
        assert_eq!(halvings(1000, 400, 258, 103), 1);
        assert_eq!(halvings(800, 400, 100, 50), 3);
        assert_eq!(halvings(100, 50, 100, 50), 0);
    }

    #[test]
    fn files_live_in_the_version_folder() {
        assert_eq!(native_folder_name("1.0.34"), "1.0.34-r5");
        assert_eq!(native_folder_name("1.0.34 beta"), "1.0.34beta-r5"); // only the kept characters
        assert_eq!(native_folder_name("1.0.34-BETA"), "1.0.34--r5"); // upper case is dropped
        assert_eq!(
            file_for("/tmp/thumbs/", "lynx:fx:Facet EQ"),
            "/tmp/thumbs/fx-facet-eq-ecf78b01.png"
        );
        assert_eq!(file_for("", "a"), file_name_for("a"));
    }

    fn picture(w: i32, h: i32, bg: [u8; 4]) -> Image {
        Image { width: w, height: h, rgba: bg.repeat((w * h) as usize) }
    }

    fn fill(img: &mut Image, x0: i32, y0: i32, x1: i32, y1: i32, c: [u8; 4]) {
        for y in y0..y1 {
            for x in x0..x1 {
                let i = ((y * img.width + x) * 4) as usize;
                img.rgba[i..i + 4].copy_from_slice(&c);
            }
        }
    }

    #[test]
    fn content_area_cuts_the_frame_around_the_controls() {
        // a flat picture has no drawn part: the whole bounds
        let flat = picture(100, 100, [10, 10, 10, 255]);
        assert_eq!(content_area(&flat, false), (0, 0, 100, 100));

        // a real block: its bounds (+2) with a 10 px margin
        let mut img = picture(100, 100, [10, 10, 10, 255]);
        fill(&mut img, 20, 20, 60, 60, [255, 0, 0, 255]);
        assert_eq!(content_area(&img, false), (10, 10, 60, 60));

        // a stray mark: keep it whole
        let mut stray = picture(100, 100, [10, 10, 10, 255]);
        fill(&mut stray, 20, 20, 22, 22, [255, 0, 0, 255]);
        assert_eq!(content_area(&stray, false), (0, 0, 100, 100));

        // a very tall editor keeps its top part at 1.3 x its width; `full` keeps the height
        let mut tall = picture(100, 200, [0, 0, 0, 255]);
        fill(&mut tall, 10, 10, 90, 190, [0, 255, 0, 255]);
        assert_eq!(content_area(&tall, false), (0, 0, 100, 130));
        assert_eq!(content_area(&tall, true), (0, 0, 100, 200));
    }

    #[test]
    fn cropping_and_trimming_keep_the_content() {
        let mut img = picture(100, 100, [10, 10, 10, 255]);
        fill(&mut img, 20, 20, 60, 60, [255, 0, 0, 255]);
        let area = content_area(&img, false);
        let cut = cropped(&img, area);
        assert_eq!((cut.width, cut.height), (60, 60));
        assert_eq!(cut.pixel(10, 10), [255, 0, 0, 255]); // the block's top-left (20,20) in the picture
        assert_eq!(cut.pixel(0, 0), [10, 10, 10, 255]);
        // a part of the area outside the picture stays transparent
        let edge = cropped(&img, (90, 90, 20, 20));
        assert_eq!(edge.pixel(0, 0), [10, 10, 10, 255]);
        assert_eq!(edge.pixel(19, 19), [0, 0, 0, 0]);
        assert_eq!(trim_to_content(&img).width, 60);
    }

    /// Derived from `demoVoice` in `src/ui/PluginThumbs.cpp`: ten 0.34 s notes with 0.06 s gaps
    /// and a quarter second more.
    #[test]
    fn the_demo_voice_is_a_gapped_phrase() {
        let rate = 44100.0;
        let voice = demo_voice(rate);
        assert_eq!(voice.len(), 187_425);
        assert!(voice.iter().all(|v| v.is_finite() && v.abs() < 1.0));
        // the envelope starts and ends each note at silence
        assert_eq!(voice[0], 0.0);
        // the gap after the first note stays empty
        assert!(voice[14_994..17_640].iter().all(|&v| v == 0.0));
        // inside a note there is sound
        assert!(voice[1_000..14_000].iter().any(|v| v.abs() > 0.01));
        // deterministic
        assert_eq!(voice, demo_voice(rate));
        // nothing to make without a rate
        assert!(demo_voice(0.0).is_empty());
        assert!(demo_voice(-1.0).is_empty());
    }
}
