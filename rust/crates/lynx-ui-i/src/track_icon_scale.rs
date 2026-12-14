//! Port of `src/core/TrackIconScale.h`: the Playlist's track icons grow with the track's height (FL 2026,
//! round 190ng, issue #222). Pure math, no JUCE. Tests from `tests/Issues190ngTests.inc`.

/// The threshold (logical px, so @150 the same). FL: between 80 and 92 px; LYNX takes 86 px at 100 %.
pub const MIN_ROW_FOR_BIG_ICON: i32 = 86;

/// The big icon's square side for a header row `row_height` px tall in a plate `plate_width` px wide (0: none).
pub fn big_icon_size(row_height: i32, plate_width: i32) -> i32 {
    if row_height < MIN_ROW_FOR_BIG_ICON {
        return 0;
    }
    let side = (row_height / 2).min(plate_width - 16);
    if side >= 24 { side } else { 0 }
}

/// The part of a header plate (x, width) the big icon is centred in: the whole plate, or with the LYNX
/// extra's insert effects column the part left of it. Returns `(x, width)`.
pub fn big_icon_area(plate_x: f32, plate_width: f32, inserts_column: f32) -> (f32, f32) {
    let width = plate_width - if inserts_column > 0.0 { inserts_column } else { 0.0 };
    (plate_x, if width > 0.0 { width } else { 0.0 })
}

/// FL's shade: each RGB channel x 0.85 (alpha kept).
pub fn shade_argb(argb: u32) -> u32 {
    let ch = |shift: u32| -> u32 {
        let v = ((argb >> shift) & 0xff) * 85 + 50;
        ((v / 100) & 0xff) << shift
    };
    (argb & 0xff00_0000) | ch(16) | ch(8) | ch(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// C++ `issues190ng_222_track_icons_grow_with_the_track` (tests/Issues190ngTests.inc).
    #[test]
    fn track_icons_grow_with_the_track() {
        // FL 2026, measured: rows 56 / 68 / 80 px no big icon, 92 / 104 / 116 px half the row
        for h in [14, 26, 56, 68, 80] {
            assert_eq!(big_icon_size(h, 100), 0);
        }
        assert_eq!(big_icon_size(92, 100), 46);
        assert_eq!(big_icon_size(104, 100), 52);
        assert_eq!(big_icon_size(116, 100), 58);
        assert_eq!(big_icon_size(300, 100), 84); // never wider than the plate
        assert_eq!(big_icon_size(300, 30), 0); // a plate too narrow for it
        // the plate's colour x 0.85 (FL: 212,169,21 -> 180,144,18)
        assert_eq!(shade_argb(0xffd4a915), 0xffb49012);
        assert_eq!(shade_argb(0x8000_0000), 0x8000_0000);
    }

    #[test]
    fn big_icon_area_reserves_inserts_column() {
        assert_eq!(big_icon_area(10.0, 200.0, 0.0), (10.0, 200.0));
        assert_eq!(big_icon_area(10.0, 200.0, -5.0), (10.0, 200.0));
        assert_eq!(big_icon_area(10.0, 200.0, 60.0), (10.0, 140.0));
        assert_eq!(big_icon_area(10.0, 50.0, 80.0), (10.0, 0.0));
    }
}
