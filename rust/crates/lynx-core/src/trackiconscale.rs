//! Issue #222 (round 190ng): the Playlist's track icons grow with the track's height, as FL
//! Studio's do; and round 190nq's centring beside the insert-effects column. Port of
//! `core/TrackIconScale.h`.

pub const MIN_ROW_FOR_BIG_ICON: i32 = 86;

// The big icon's square side for a header row `row_height` px tall in a plate `plate_width` px wide
// (0: none).
pub const fn big_icon_size(row_height: i32, plate_width: i32) -> i32 {
    if row_height < MIN_ROW_FOR_BIG_ICON {
        return 0;
    }
    let m = if row_height / 2 < plate_width - 16 { row_height / 2 } else { plate_width - 16 };
    if m >= 24 { m } else { 0 }
}

// The part of a header plate (x, width) the big icon is centred in: the whole plate, or with the
// insert effects column the part left of it.
pub const fn big_icon_area(plate_x: f32, plate_width: f32, inserts_column: f32) -> (f32, f32) {
    let width = plate_width - if inserts_column > 0.0 { inserts_column } else { 0.0 };
    (plate_x, if width > 0.0 { width } else { 0.0 })
}

// FL's shade: each RGB channel x 0.85 (alpha kept).
pub const fn shade_argb(argb: u32) -> u32 {
    const fn ch(argb: u32, shift: u32) -> u32 {
        (((argb >> shift) & 0xff) * 85 + 50) / 100 << shift
    }
    (argb & 0xff00_0000) | ch(argb, 16) | ch(argb, 8) | ch(argb, 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    // bugs190nq_222_big_icon_centred_beside_the_insert_effects_column
    #[test]
    fn big_icon_centred_beside_the_insert_effects_column() {
        // no column: the whole plate
        assert_eq!(big_icon_area(4.0, 200.0, 0.0), (4.0, 200.0));
        // with the insert effects column (104 px at the plate's right): the part left of it
        let (x, w) = big_icon_area(4.0, 300.0, 104.0);
        assert!(x == 4.0 && w == 196.0);
        assert_eq!(x + w * 0.5, 102.0); // the icon's centre: the middle of the name / controls part
        assert_eq!(big_icon_area(4.0, 50.0, 104.0).1, 0.0);
        assert_eq!(big_icon_size(112, w as i32), 56);
        // the plate's shade (212,169,21 -> 180,144,18)
        assert_eq!(shade_argb(0xFFD4A915), 0xFFB49012);
    }
}
