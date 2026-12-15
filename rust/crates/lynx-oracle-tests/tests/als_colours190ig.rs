//! Translation of `als190ig_live_colour_table` from `tests/AlsColours190igTests.inc`, against the
//! public Live colour table in `lynx-formats`.
//! Skipped: the `alsColour` (LYNX approximation palette) leg of the round-trip loop — that palette
//! is not ported in Rust (`lynx-formats` exposes only Live's table and the nearest-index lookup);
//! and `als190ig_import_colours_follow_the_layout`, which drives a full `.als` import of the C++
//! test's rich-set fixture (no Rust equivalent of that fixture builder).

use lynx_formats::als::{colour_index, live_colour};

#[test]
fn als190ig_live_colour_table() {
    // the colours round 190ia measured on screen in Live's "Patience" demo set, by their indices
    let measured: [(i32, u32); 13] = [
        (2, 0xffcc9927),
        (3, 0xfff7f47c),
        (25, 0xffb677c6),
        (32, 0xffd2e498),
        (33, 0xffbad074),
        (34, 0xff9bc48d),
        (35, 0xffd4fde1),
        (36, 0xffcdf1f8),
        (41, 0xffa9a9a9),
        (42, 0xffc6928b),
        (50, 0xff85a5c2),
        (52, 0xffa595b5),
        (55, 0xff7b7b7b),
    ];
    for (index, colour) in measured {
        assert_eq!(live_colour(index), colour, "index {index}");
    }
    assert_eq!(live_colour(-1), 0);
    assert_eq!(live_colour(70), 0);
    // every row of the 14 x 5 chooser ends in its grey
    assert_eq!(live_colour(13), 0xffffffff);
    assert_eq!(live_colour(27), 0xffd0d0d0);
    assert_eq!(live_colour(69), 0xff3c3c3c);
    for i in 0..70 {
        assert_ne!(live_colour(i), 0, "index {i}");
        assert_eq!(colour_index(live_colour(i)), i, "index {i}"); // (the export gives Live's index back)
    }
}
