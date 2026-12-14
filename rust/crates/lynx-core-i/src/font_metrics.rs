//! Port of `src/core/FontMetrics.h`: the vertical metrics of a TrueType / OpenType font, read and rescaled in memory.
//!
//! JUCE sizes text by "height" = the font's ascent + descent (hhea, or OS/2 typo with USE_TYPO_METRICS), not by its em.
//! A font with tall metrics draws smaller letters at the same height. `with_vertical_extent` gives a font file the same
//! glyphs with its ascent + descent set to a fraction of its em (hhea, OS/2 typo and win, the ascent : descent ratio
//! kept), so it draws as large as a font with that extent.

/// The font's vertical metrics; `None` when it has no head / hhea table (or is not a font).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vertical {
    pub units_per_em: i32,
    /// descent negative, as in the file
    pub hhea_ascent: i32,
    pub hhea_descent: i32,
    /// OS/2; 0 when the font has no OS/2 table
    pub typo_ascent: i32,
    pub typo_descent: i32,
    /// OS/2; both positive
    pub win_ascent: i32,
    pub win_descent: i32,
    /// OS/2 fsSelection bit 7
    pub use_typo_metrics: bool,
}

impl Vertical {
    pub fn extent(&self) -> f64 {
        if self.units_per_em > 0 {
            // i64 difference: a hand-built Vertical can hold i32::MAX / i32::MIN, whose i32 difference overflows
            (self.hhea_ascent as i64 - self.hhea_descent as i64) as f64 / self.units_per_em as f64
        } else {
            0.0
        }
    }
}

fn u32_at(d: &[u8], at: usize) -> u32 {
    let Some(b) = at.checked_add(4).and_then(|end| d.get(at..end)) else { return 0 };
    ((b[0] as u32) << 24) | ((b[1] as u32) << 16) | ((b[2] as u32) << 8) | b[3] as u32
}

fn u16_at(d: &[u8], at: usize) -> u16 {
    let Some(b) = at.checked_add(2).and_then(|end| d.get(at..end)) else { return 0 };
    ((b[0] as u16) << 8) | b[1] as u16
}

fn s16_at(d: &[u8], at: usize) -> i32 {
    u16_at(d, at) as i16 as i32
}

fn put16(d: &mut [u8], at: usize, v: i64) {
    let u = v as u32;
    if let Some(b) = at.checked_add(2).and_then(|end| d.get_mut(at..end)) {
        b[0] = (u >> 8) as u8;
        b[1] = u as u8;
    }
}

/// Offset of table `tag` in a single font file (not a collection), 0 when it is missing or out of the data.
fn table(d: &[u8], tag: &[u8; 4], min_length: usize) -> usize {
    if d.len() < 12 {
        return 0;
    }
    let count = u16_at(d, 4) as usize;
    for i in 0..count {
        let at = 12 + 16 * i;
        if at + 16 > d.len() {
            return 0;
        }
        if &d[at..at + 4] == tag {
            let offset = u32_at(d, at + 8) as usize;
            let length = u32_at(d, at + 12) as usize;
            let fits = length >= min_length && offset.checked_add(min_length).is_some_and(|end| end <= d.len());
            return if fits { offset } else { 0 };
        }
    }
    0
}

/// The font's vertical metrics; `None` when it has no head / hhea table (or is not a font).
pub fn read(data: &[u8]) -> Option<Vertical> {
    let head = table(data, b"head", 54);
    let hhea = table(data, b"hhea", 36);
    if head == 0 || hhea == 0 {
        return None;
    }
    let mut v = Vertical {
        units_per_em: u16_at(data, head + 18) as i32,
        hhea_ascent: s16_at(data, hhea + 4),
        hhea_descent: s16_at(data, hhea + 6),
        typo_ascent: 0,
        typo_descent: 0,
        win_ascent: 0,
        win_descent: 0,
        use_typo_metrics: false,
    };
    let os2 = table(data, b"OS/2", 78);
    if os2 != 0 {
        v.use_typo_metrics = (u16_at(data, os2 + 62) & 0x80) != 0;
        v.typo_ascent = s16_at(data, os2 + 68);
        v.typo_descent = s16_at(data, os2 + 70);
        v.win_ascent = u16_at(data, os2 + 74) as i32;
        v.win_descent = u16_at(data, os2 + 76) as i32;
    }
    if v.units_per_em <= 0 {
        return None;
    }
    Some(v)
}

/// A copy of the font whose ascent + descent is `em_fraction` of its em in every table JUCE / FreeType / HarfBuzz read
/// (hhea; OS/2 typo and win), each ascent : descent kept. Empty when the data is not a font this can read.
pub fn with_vertical_extent(data: &[u8], em_fraction: f64) -> Vec<u8> {
    let Some(v) = read(data) else { return Vec::new() };
    if !em_fraction.is_finite() || em_fraction <= 0.0 || v.extent() <= 0.0 {
        return Vec::new();
    }
    let mut out = data.to_vec();
    let target = em_fraction * v.units_per_em as f64;
    // i64 split: a huge finite fraction saturates the i32 casts instead of overflowing `target - a`
    let split = |ascent: i32, descent_magnitude: i32| -> Option<(i64, i64)> {
        let total = ascent as f64 + descent_magnitude as f64;
        if total <= 0.0 {
            return None;
        }
        let a = (target * ascent as f64 / total).round().clamp(i32::MIN as f64, i32::MAX as f64) as i64;
        let b = target.round().clamp(i32::MIN as f64, i32::MAX as f64) as i64 - a;
        Some((a, b))
    };
    let hhea = table(&out, b"hhea", 36);
    if let Some((a, b)) = split(v.hhea_ascent, -v.hhea_descent) {
        put16(&mut out, hhea + 4, a);
        put16(&mut out, hhea + 6, -b);
    }
    let os2 = table(&out, b"OS/2", 78);
    if os2 != 0 {
        if let Some((a, b)) = split(v.typo_ascent, -v.typo_descent) {
            put16(&mut out, os2 + 68, a);
            put16(&mut out, os2 + 70, -b);
        }
        if let Some((a, b)) = split(v.win_ascent, v.win_descent) {
            put16(&mut out, os2 + 74, a);
            put16(&mut out, os2 + 76, b);
        }
    }
    out
}

/// DejaVu Sans's ascent + descent (1901 + 483 of 2048 units): the size letters had on Linux up to LYNX SHARE 0.1.23.
pub const DEJAVU_SANS_EXTENT: f64 = (1901.0 + 483.0) / 2048.0;

#[cfg(test)]
mod tests {
    use super::*;

    /// A font file with only the tables FontMetrics reads (head, hhea, OS/2), Open Sans's values.
    fn tiny_font(upem: i32, ascent: i32, descent: i32, use_typo: bool) -> Vec<u8> {
        let mut d = vec![0u8; 12 + 3 * 16];
        let put16 = |d: &mut Vec<u8>, at: usize, v: i32| {
            d[at] = ((v as u32) >> 8) as u8;
            d[at + 1] = v as u8;
        };
        let put32 = |d: &mut Vec<u8>, at: usize, v: u32| {
            for k in 0..4 {
                d[at + k] = (v >> (24 - 8 * k)) as u8;
            }
        };
        put16(&mut d, 4, 3);
        let tags: [&[u8; 4]; 3] = [b"head", b"hhea", b"OS/2"];
        let lengths = [54usize, 36, 96];
        for i in 0..3 {
            let entry = 12 + 16 * i;
            d[entry..entry + 4].copy_from_slice(tags[i]);
            let offset = d.len() as u32;
            put32(&mut d, entry + 8, offset);
            put32(&mut d, entry + 12, lengths[i] as u32);
            let n = d.len();
            d.resize(n + lengths[i], 0);
        }
        let head = 12 + 48;
        let hhea = head + 54;
        let os2 = hhea + 36;
        put16(&mut d, head + 18, upem);
        put16(&mut d, hhea + 4, ascent);
        put16(&mut d, hhea + 6, -descent);
        put16(&mut d, os2 + 62, if use_typo { 0x80 } else { 0 });
        put16(&mut d, os2 + 68, ascent);
        put16(&mut d, os2 + 70, -descent);
        put16(&mut d, os2 + 74, ascent);
        put16(&mut d, os2 + 76, descent);
        d
    }

    // bugs190ir_font_metrics_set_the_extent_and_keep_the_ratio
    #[test]
    fn sets_the_extent_and_keeps_the_ratio() {
        let font = tiny_font(2048, 2189, 600, true); // Open Sans
        let before = read(&font).unwrap();
        assert_eq!(
            (before.units_per_em, before.hhea_ascent, before.hhea_descent, before.use_typo_metrics),
            (2048, 2189, -600, true)
        );
        assert!((before.extent() - 1.3618).abs() < 0.001);
        let scaled = with_vertical_extent(&font, DEJAVU_SANS_EXTENT);
        assert_eq!(scaled.len(), font.len());
        let after = read(&scaled).unwrap();
        assert!((after.extent() - DEJAVU_SANS_EXTENT).abs() < 0.001);
        // 2384 units in all, split as 2189 : 600 (1871 + 513); typo and win alike
        assert_eq!(after.hhea_ascent - after.hhea_descent, 2384);
        assert_eq!(after.hhea_ascent, 1871);
        assert_eq!((after.typo_ascent, after.typo_descent), (after.hhea_ascent, after.hhea_descent));
        assert_eq!((after.win_ascent, after.win_descent), (1871, 513));
        assert_eq!((after.units_per_em, after.use_typo_metrics), (2048, true));
        // the letters grow by the extents' ratio: 1.362 / 1.164 = +17 % at the same JUCE height
        assert!((before.extent() / after.extent() - 1.17).abs() < 0.01);
        // not a font: nothing
        let junk = vec![7u8; 40];
        assert!(read(&junk).is_none());
        assert!(with_vertical_extent(&junk, 1.0).is_empty());
        assert!(with_vertical_extent(&font[..20], 1.0).is_empty()); // (cut short)
    }

    fn lcg(seed: &mut u64) -> u64 {
        *seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        *seed
    }

    #[test]
    fn arbitrary_bytes_and_text_never_panic() {
        let mut seed = 0x1234_5678_9abc_def0u64;
        for _ in 0..300 {
            let len = (lcg(&mut seed) % 400) as usize;
            let bytes: Vec<u8> = (0..len).map(|_| (lcg(&mut seed) >> 24) as u8).collect();
            let _ = read(&bytes);
            let fraction = (lcg(&mut seed) % 2000) as f64 / 100.0;
            let _ = with_vertical_extent(&bytes, fraction);
        }
        // arbitrary Unicode text, read as the bytes a font file would hold
        for text in ["", "é", "日本語", "İ ß \u{10FFFF}", "\0\u{7F}", &"a".repeat(1000)] {
            assert!(read(text.as_bytes()).is_none());
            assert!(with_vertical_extent(text.as_bytes(), 1.0).is_empty());
        }
        // degenerate fractions never panic either
        for fraction in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            let _ = with_vertical_extent(&tiny_font(2048, 2189, 600, true), fraction);
        }
    }

    #[test]
    fn arbitrary_unicode_and_extreme_metrics_never_panic() {
        let mut seed = 0xfeed_face_cafe_beefu64;
        let fractions = [0.0, -1.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY, 1e300, -1e300, 1e9];
        for _ in 0..200 {
            // arbitrary Unicode scalar values (surrogates filtered out), incl. controls and NUL
            let mut text = String::new();
            for _ in 0..(lcg(&mut seed) % 200) {
                let cp = (lcg(&mut seed) >> 32) as u32 % 0x11_0000;
                text.push(char::from_u32(cp).unwrap_or('\u{FFFD}'));
            }
            let _ = read(text.as_bytes());
            for &f in &fractions {
                let _ = with_vertical_extent(text.as_bytes(), f);
            }
            // a public Vertical can hold any i32s: extent() must not overflow on them
            let v = Vertical {
                units_per_em: lcg(&mut seed) as u32 as i32,
                hhea_ascent: lcg(&mut seed) as u32 as i32,
                hhea_descent: lcg(&mut seed) as u32 as i32,
                typo_ascent: 0,
                typo_descent: 0,
                win_ascent: 0,
                win_descent: 0,
                use_typo_metrics: false,
            };
            let e = v.extent();
            assert!(v.units_per_em <= 0 || e.is_finite(), "{e}");
        }
        // regression: i32::MAX - i32::MIN overflowed extent() in debug builds
        let v = Vertical {
            units_per_em: 1,
            hhea_ascent: i32::MAX,
            hhea_descent: i32::MIN,
            typo_ascent: 0,
            typo_descent: 0,
            win_ascent: 0,
            win_descent: 0,
            use_typo_metrics: false,
        };
        assert_eq!(v.extent(), 4_294_967_295.0);
    }

    #[test]
    fn extent_is_monotonic_and_extreme_fractions_do_not_panic() {
        let mut seed = 99u64;
        for _ in 0..100 {
            let mut v = Vertical {
                units_per_em: (lcg(&mut seed) % 10000 + 1) as i32,
                hhea_ascent: (lcg(&mut seed) % 4000) as i32 + 2000,
                hhea_descent: -((lcg(&mut seed) % 2000) as i32),
                typo_ascent: 0,
                typo_descent: 0,
                win_ascent: 0,
                win_descent: 0,
                use_typo_metrics: false,
            };
            let first = v.extent();
            v.hhea_ascent += 500; // a taller ascent never shrinks the extent
            assert!(v.extent() >= first);
            let taller = v.extent();
            v.hhea_descent -= 500; // nor does a deeper descent
            assert!(v.extent() >= taller);
            let deepest = v.extent();
            v.units_per_em *= 2; // a larger em at the same metrics never grows it
            assert!(v.extent() <= deepest);
        }
        // regression: a negative ascent with an infinite/huge fraction overflowed `target - a`
        let negative = tiny_font(2048, -500, 1000, true);
        for &f in &[f64::INFINITY, f64::NAN, 1e9, 1e300] {
            let _ = with_vertical_extent(&negative, f);
        }
        // non-finite fractions are not fonts at the asked extent: empty, like a non-font
        let font = tiny_font(2048, 2189, 600, true);
        for &f in &[f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert!(with_vertical_extent(&font, f).is_empty(), "{f}");
        }
    }

    #[test]
    fn truncations_and_mutations_of_a_valid_font_never_panic() {
        // random bytes almost never form a valid table directory, so walk the structured paths directly:
        // every truncation of a real tiny font, and single-byte mutations at every offset
        let font = tiny_font(2048, 2189, 600, true);
        for len in 0..=font.len() {
            let _ = read(&font[..len]);
            let scaled = with_vertical_extent(&font[..len], 1.25);
            assert!(scaled.is_empty() || scaled.len() == len, "len={len}");
        }
        for at in 0..font.len() {
            for value in [0x00u8, 0x80, 0xFF, 0x7F] {
                let mut mutated = font.clone();
                mutated[at] = value;
                if let Some(v) = read(&mutated) {
                    assert!(v.units_per_em > 0, "at={at} value={value:#x}");
                    assert!(v.extent().is_finite());
                }
                for fraction in [0.0, 0.5, 1.0, DEJAVU_SANS_EXTENT, 100.0] {
                    let scaled = with_vertical_extent(&mutated, fraction);
                    assert!(scaled.is_empty() || scaled.len() == mutated.len(), "at={at} value={value:#x}");
                    if read(&mutated).is_some_and(|v| v.extent() > 0.0) && fraction > 0.0 {
                        assert!(read(&scaled).is_some(), "at={at} value={value:#x} fraction={fraction}");
                    }
                }
            }
        }
        // a directory claiming a huge table count or a u32-max offset is refused, not walked off the end
        let mut wild = font.clone();
        wild[4] = 0xFF;
        wild[5] = 0xFF;
        let _ = read(&wild);
        let _ = with_vertical_extent(&wild, 1.0);
    }

    #[test]
    fn extent_grows_with_the_ascent_and_scaling_keeps_the_ratio() {
        let mut last = 0.0;
        for ascent in [0, 500, 1000, 1500, 1901, 2189, 3000] {
            let v = read(&tiny_font(2048, ascent, 483, true)).unwrap();
            assert!(v.extent() >= last);
            last = v.extent();
        }
        // the scaled font has the asked extent and the original ascent : descent ratio (within a unit)
        let font = tiny_font(2048, 2189, 600, true);
        for fraction in [0.5, 1.0, DEJAVU_SANS_EXTENT, 1.5] {
            let scaled = with_vertical_extent(&font, fraction);
            let v = read(&scaled).unwrap();
            assert!((v.extent() - fraction).abs() < 1.0 / 2048.0);
            let total = (v.hhea_ascent - v.hhea_descent) as f64;
            let expected = fraction * 2048.0 * 2189.0 / 2789.0;
            assert!((v.hhea_ascent as f64 - expected).abs() <= 1.5);
            assert!(total > 0.0);
        }
    }

    // bugs190ir_bundled_open_sans_is_read
    #[test]
    fn bundled_open_sans_is_read() {
        // the font LYNX brings (resources/fonts): Open Sans 2189 / -600 of 2048 with USE_TYPO_METRICS
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../resources/fonts/OpenSans-Regular.ttf");
        let Ok(data) = std::fs::read(path) else { return };
        let v = read(&data).unwrap();
        assert_eq!(
            (v.units_per_em, v.hhea_ascent, v.hhea_descent, v.use_typo_metrics),
            (2048, 2189, -600, true)
        );
        let scaled = with_vertical_extent(&data, DEJAVU_SANS_EXTENT);
        let s = read(&scaled).unwrap();
        assert_eq!((s.hhea_ascent, s.hhea_descent), (1871, -513));
        assert_eq!((s.typo_ascent, s.typo_descent), (1871, -513));
        // (its win metrics are taller, 2302 + 651: scaled to the same 2384 units in their own ratio)
        assert_eq!((v.win_ascent, v.win_descent), (2302, 651));
        assert_eq!(s.win_ascent + s.win_descent, 2384);
        assert_eq!(s.win_ascent, 1858);
        // only the six metric fields changed (12 bytes at most)
        let changed = data.iter().zip(&scaled).filter(|(a, b)| a != b).count();
        assert_eq!(scaled.len(), data.len());
        assert!(changed > 0 && changed <= 12);
    }

    /// A font file with only head and hhea (no OS/2), for the fonts that carry no typo / win metrics.
    fn hhea_only_font(upem: i32, ascent: i32, descent: i32) -> Vec<u8> {
        let mut d = vec![0u8; 12 + 2 * 16];
        d[5] = 2;
        for (i, (tag, len)) in [(b"head", 54u32), (b"hhea", 36)].into_iter().enumerate() {
            let entry = 12 + 16 * i;
            d[entry..entry + 4].copy_from_slice(tag);
            let offset = d.len() as u32;
            d[entry + 8..entry + 12].copy_from_slice(&offset.to_be_bytes());
            d[entry + 12..entry + 16].copy_from_slice(&len.to_be_bytes());
            d.resize(d.len() + len as usize, 0);
        }
        let (head, hhea) = (12 + 32, 12 + 32 + 54);
        d[head + 18..head + 20].copy_from_slice(&(upem as u16).to_be_bytes());
        d[hhea + 4..hhea + 6].copy_from_slice(&(ascent as u16).to_be_bytes());
        d[hhea + 6..hhea + 8].copy_from_slice(&((-descent) as u16).to_be_bytes());
        d
    }

    #[test]
    fn short_and_junk_font_data_is_refused() {
        // nothing, one byte, less than a table directory, a zeroed directory: not a font, never a panic
        for data in [&[][..], &[0][..], &[0; 11][..], &[0; 12][..]] {
            assert!(read(data).is_none(), "{} bytes", data.len());
            assert!(with_vertical_extent(data, 1.0).is_empty());
        }
        // a directory that claims entries it does not hold
        let mut d = vec![0u8; 12];
        d[5] = 3;
        assert!(read(&d).is_none());
        // an entry whose table runs past the data (offset 12 + length 54 > 28)
        let mut d = vec![0u8; 12 + 16];
        d[5] = 1;
        d[12..16].copy_from_slice(b"head");
        d[20..24].copy_from_slice(&12u32.to_be_bytes());
        d[24..28].copy_from_slice(&54u32.to_be_bytes());
        assert!(read(&d).is_none());
        // head without hhea (and hhea without head) is not enough
        assert!(read(&hhea_only_font(2048, 2189, 600)[..12 + 32 + 54]).is_none());
    }

    #[test]
    fn a_font_without_os2_scales_hhea_only() {
        // vertical metrics need head / hhea only: no cmap, glyf or name table is read
        let font = hhea_only_font(2048, 2189, 600);
        let v = read(&font).unwrap();
        assert_eq!((v.typo_ascent, v.win_ascent, v.use_typo_metrics), (0, 0, false));
        assert!((v.extent() - 2789.0 / 2048.0).abs() < 1e-12);
        let scaled = with_vertical_extent(&font, DEJAVU_SANS_EXTENT);
        assert_eq!(scaled.len(), font.len());
        let s = read(&scaled).unwrap();
        assert_eq!(s.hhea_ascent - s.hhea_descent, 2384);
        assert!((s.extent() - DEJAVU_SANS_EXTENT).abs() < 1.0 / 2048.0);
        // nothing to scale in the missing OS/2 table
        assert_eq!((s.typo_ascent, s.win_ascent), (0, 0));
    }

    #[test]
    fn zero_and_negative_extents_are_refused() {
        // a font with no height: read, but no extent to set
        let flat = tiny_font(2048, 0, 0, true);
        assert_eq!(read(&flat).unwrap().extent(), 0.0);
        assert!(with_vertical_extent(&flat, 1.0).is_empty());
        // a positive hhea descent (the descent line above the ascent): negative extent
        let upside_down = tiny_font(2048, 100, -1000, true);
        assert!(read(&upside_down).unwrap().extent() < 0.0);
        assert!(with_vertical_extent(&upside_down, 1.0).is_empty());
        // units per em 0 or negative: not a font, extent 0
        assert!(read(&tiny_font(0, 2189, 600, true)).is_none());
        let v = Vertical {
            units_per_em: -2048,
            hhea_ascent: 2189,
            hhea_descent: -600,
            typo_ascent: 0,
            typo_descent: 0,
            win_ascent: 0,
            win_descent: 0,
            use_typo_metrics: false,
        };
        assert_eq!(v.extent(), 0.0);
    }

    #[test]
    fn extreme_ascent_descent_ratios_scale() {
        // the widest ratios the i16 fields hold: all ascent, all descent, and equal
        for (ascent, descent) in [(32767, 0), (1, 32767), (32767, 32767)] {
            let font = tiny_font(2048, ascent, descent, true);
            assert!(read(&font).unwrap().extent() > 0.0);
            let s = read(&with_vertical_extent(&font, 1.0)).unwrap();
            assert!((s.extent() - 1.0).abs() <= 1.0 / 2048.0, "{ascent}/{descent}: {}", s.extent());
            let total = (ascent + descent) as f64;
            if total > 0.0 {
                let expected = 2048.0 * ascent as f64 / total;
                assert!((s.hhea_ascent as f64 - expected).abs() <= 1.5, "{ascent}/{descent}");
            }
        }
        // the largest extent the i16 fields hold: 32767 units
        let font = tiny_font(2048, 2189, 600, true);
        let s = read(&with_vertical_extent(&font, 32767.0 / 2048.0)).unwrap();
        assert_eq!(s.hhea_ascent - s.hhea_descent, 32767);
        // scaling to the extent a font already has changes no byte
        let extent = read(&font).unwrap().extent();
        assert_eq!(with_vertical_extent(&font, extent), font);
    }

    // Case pin: FontMetrics.h matches table tags with memcmp, byte-exact. A case-variant
    // tag is a missing table: head/hhea then refuse the font, OS/2 just reads as absent.
    #[test]
    fn table_tags_match_case_sensitively() {
        let font = tiny_font(2048, 2189, 600, true);
        assert!(read(&font).is_some());
        // directory order in tiny_font: head (12), hhea (28), OS/2 (44)
        for (at, tag) in [(12, b"HEAD".as_slice()), (12, b"Head".as_slice()), (28, b"HHEA".as_slice()), (28, b"hHea".as_slice())] {
            let mut mutated = font.clone();
            mutated[at..at + 4].copy_from_slice(tag);
            assert!(read(&mutated).is_none(), "tag at {at}: {}", String::from_utf8_lossy(tag));
            assert!(with_vertical_extent(&mutated, 1.0).is_empty());
        }
        for tag in [b"os/2".as_slice(), b"Os/2".as_slice(), b"OS\\2".as_slice()] {
            let mut mutated = font.clone();
            mutated[44..48].copy_from_slice(tag);
            let v = read(&mutated).expect("head+hhea still read");
            assert_eq!((v.typo_ascent, v.win_ascent, v.use_typo_metrics), (0, 0, false), "tag: {}", String::from_utf8_lossy(tag));
            assert!(v.extent() > 0.0);
        }
    }
}
