//! Port of `src/core/TrackIconScale.h`: Playlist track icons growing into a centred watermark on tall rows.

/// Minimum logical row height (px) for the big centred watermark icon.
pub const MIN_ROW_FOR_BIG_ICON: i32 = 86;

/// The big icon's square side for a header row `row_height` px tall in a plate `plate_width` px wide (`0` = none).
pub const fn big_icon_size(row_height: i32, plate_width: i32) -> i32 {
    if row_height < MIN_ROW_FOR_BIG_ICON {
        return 0;
    }
    let half = row_height / 2;
    let max_plate = plate_width - 16;
    let side = if half < max_plate { half } else { max_plate };
    if side >= 24 { side } else { 0 }
}

/// The part of a header plate `(x, width)` the big icon is centred in: the whole plate, or with the
/// insert-effects column at the right, the part left of it.
pub const fn big_icon_area(plate_x: f32, plate_width: f32, inserts_column: f32) -> (f32, f32) {
    let col = if inserts_column > 0.0 { inserts_column } else { 0.0 };
    let width = plate_width - col;
    (plate_x, if width > 0.0 { width } else { 0.0 })
}

/// FL's watermark shade: each RGB channel * 0.85 (alpha kept).
pub const fn shade_argb(argb: u32) -> u32 {
    let r = (((argb >> 16) & 0xff) * 85 + 50) / 100;
    let g = (((argb >> 8) & 0xff) * 85 + 50) / 100;
    let b = ((argb & 0xff) * 85 + 50) / 100;
    (argb & 0xff00_0000) | (r << 16) | (g << 8) | b
}

#[cfg(test)]
mod tests {
    use super::*;

    // tests/Issues190ngTests.inc
    #[test]
    fn issues190ng_222_track_icons_grow_with_the_track() {
        for h in [14, 26, 56, 68, 80] {
            assert_eq!(big_icon_size(h, 100), 0);
        }
        assert_eq!(big_icon_size(92, 100), 46);
        assert_eq!(big_icon_size(104, 100), 52);
        assert_eq!(big_icon_size(116, 100), 58);
        assert_eq!(big_icon_size(300, 100), 84); // never wider than the plate
        assert_eq!(big_icon_size(300, 30), 0); // a plate too narrow for it
        // the plate's colour x 0.85 (FL: 212,169,21 -> 180,144,18)
        assert_eq!(shade_argb(0xffd4_a915), 0xffb4_9012);
        assert_eq!(shade_argb(0x8000_0000), 0x8000_0000);
    }

    // tests/Bugs190nqTests.inc
    #[test]
    fn bugs190nq_222_big_icon_centred_beside_the_insert_effects_column() {
        assert_eq!(big_icon_area(4.0, 200.0, 0.0), (4.0, 200.0));
        let (x, w) = big_icon_area(4.0, 300.0, 104.0);
        assert_eq!(x, 4.0);
        assert_eq!(w, 196.0);
        assert_eq!(x + w * 0.5, 102.0);
        assert_eq!(big_icon_area(4.0, 50.0, 104.0).1, 0.0);
        assert_eq!(big_icon_size(112, w as i32), 56);
    }
}
