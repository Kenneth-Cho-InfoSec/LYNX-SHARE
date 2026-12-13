//! Port of `src/core/MiddleEllipsis.h`: FL's middle ellipsis for names too long for their box.
//!
//! Keeps the start and the end with `".."` between them (`"Titey..m #2"`, `"WA_..6BPM"`), so
//! trailing numbers, BPM and `"#2"` stay readable. The start and end each take about half of the
//! room by width, not by letter count.

/// How many characters of an `n`-character text to keep at its start and at its end so that
/// `start + ".." + end` fits in `width`, where `dots` is the width of `".."`.
///
/// `width_of(first, count)` measures `count` characters starting at `first`.
/// Returns `(n, 0)` when the whole text fits; `(0, 0)` when not even one character on each side fits.
pub fn split(
    n: i32,
    width: f32,
    dots: f32,
    mut width_of: impl FnMut(i32, i32) -> f32,
) -> (i32, i32) {
    if n <= 0 || width_of(0, n) <= width {
        return (n.max(0), 0);
    }
    let room = width - dots;
    if room <= 0.0 {
        return (0, 0);
    }
    // The start: the longest prefix within half the room (always keeps one character for the end).
    let mut head = 0;
    while head + 1 < n - 1 && width_of(0, head + 1) <= room * 0.5 {
        head += 1;
    }
    if head == 0 {
        return (0, 0);
    }
    let left = room - width_of(0, head);
    let mut tail = 0;
    while tail + 1 <= n - head - 1 && width_of(n - tail - 1, tail + 1) <= left {
        tail += 1;
    }
    if tail == 0 {
        return (0, 0);
    }
    (head, tail)
}

#[cfg(test)]
mod tests {
    use super::*;

    // tests/Rackmix190ioTests.inc
    #[test]
    fn rackmix190io_middle_ellipsis() {
        let fixed = |_: i32, count: i32| count as f32 * 7.0; // 7 px per character
        // fits: unchanged
        assert_eq!(split(12, 84.0, 8.0, fixed), (12, 0));
        // "Titey Tom #2" (12 characters, 84 px) in 70 px: 62 px for the parts, 4 at the start (28), the end the rest (4)
        let (head, tail) = split(12, 70.0, 8.0, fixed);
        assert_eq!(head, 4);
        assert_eq!(tail, 4);
        assert!((head + tail) as f32 * 7.0 + 8.0 <= 70.0);
        assert!(head + tail < 12);
        // every width: the result fits, the end is never shorter than the start, at least one character is dropped
        for w in 30..84 {
            let (h, t) = split(12, w as f32, 8.0, fixed);
            assert!(h > 0 && t >= h);
            assert!((h + t) as f32 * 7.0 + 8.0 <= w as f32);
            assert!(h + t <= 11);
        }
        // no room: nothing
        assert_eq!(split(12, 12.0, 8.0, fixed), (0, 0));
        // a wide start and narrow end letters (by width, not by letters): "WWWW iiii"
        let mixed = |first: i32, count: i32| {
            let mut w = 0.0f32;
            for i in first..(first + count) {
                w += if i < 4 { 12.0 } else { 3.0 };
            }
            w
        };
        let (h2, t2) = split(9, 40.0, 6.0, mixed);
        assert!(h2 == 1 && t2 >= 3); // one W (12 px of 17) then the narrow end
    }
}
