//! The Piano roll's keyboard styles. Port of `core/PianoKeys.h`.
//!
//! "Flat": every key is one row of the note grid. "Piano": a traditional keyboard on the same
//! rows, the white keys wider than their rows and meeting behind the black keys. "FL": FL Studio
//! 2026's keyboard, the white keys meeting behind the black keys as in "Piano" (the line drawing
//! differs, which is the paint's business). The rows of the note grid stay where they are in
//! every style.

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Style {
    Flat,
    Piano,
    #[default]
    Fl,
}

// FL's keyboard is the default since round 190oo (design review O-2).
pub fn default_style() -> Style {
    Style::Fl
}

// "Piano" and "FL": the white keys reach behind the black keys (a click right of a black key
// plays a white key).
pub fn white_keys_meet(style: Style) -> bool {
    matches!(style, Style::Piano | Style::Fl)
}

// `ui-options.txt` "prKeyStyle2": any other number reads as the default.
pub fn style_from_int(value: i32) -> Style {
    match value {
        0 => Style::Flat,
        1 => Style::Piano,
        2 => Style::Fl,
        _ => default_style(),
    }
}

pub fn is_black(key: i32) -> bool {
    let n = key.rem_euclid(12);
    matches!(n, 1 | 3 | 6 | 8 | 10)
}

// Piano style: the white key above a black key's row covers the top `upper_part` pixels of what
// the black key leaves free, the white key below it the rest.
pub fn upper_part(row_height: i32) -> i32 {
    row_height / 2
}

// Piano and FL styles: a white key has a line along the bottom of its own row when the key below
// it is white too (C over B, F over E).
pub fn line_below(key: i32) -> bool {
    !is_black(key) && key > 0 && !is_black(key - 1)
}

// The key a point of the keyboard plays. `row_key` is the key of the note grid's row under the
// point, `y_in_row` the point's distance from the row's top, `x` its distance from the keyboard's
// left edge and `black_width` the length of a black key.
pub fn key_at(style: Style, row_key: i32, y_in_row: i32, row_height: i32, x: i32, black_width: i32) -> i32 {
    if !white_keys_meet(style) || !is_black(row_key) || x < black_width {
        return row_key;
    }
    let key = if y_in_row < upper_part(row_height) { row_key + 1 } else { row_key - 1 };
    key.clamp(0, 127)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pianokeys190j_flat_style_plays_the_rows_key() {
        for key in 0..128 {
            for x in [0, 30, 59] {
                for y in [0, 6, 13] {
                    assert_eq!(key_at(Style::Flat, key, y, 14, x, 36), key);
                }
            }
        }
    }

    #[test]
    fn pianokeys190j_piano_style_white_keys_meet_behind_the_black_keys() {
        let (row_height, black_width) = (14, 36);
        assert_eq!(key_at(Style::Piano, 61, 0, row_height, 0, black_width), 61);
        assert_eq!(key_at(Style::Piano, 61, 13, row_height, black_width - 1, black_width), 61);
        assert_eq!(key_at(Style::Piano, 60, 0, row_height, 50, black_width), 60);
        assert_eq!(key_at(Style::Piano, 60, 13, row_height, 0, black_width), 60);
        // to the right of C#5: D5 above the middle, C5 below it
        assert_eq!(key_at(Style::Piano, 61, 0, row_height, black_width, black_width), 62);
        assert_eq!(key_at(Style::Piano, 61, 6, row_height, 50, black_width), 62);
        assert_eq!(key_at(Style::Piano, 61, 7, row_height, 50, black_width), 60);
        assert_eq!(key_at(Style::Piano, 61, 13, row_height, 50, black_width), 60);
        for key in 0..128 {
            for y in 0..row_height {
                let k = key_at(Style::Piano, key, y, row_height, black_width + 3, black_width);
                assert!((0..=127).contains(&k) && (k - key).abs() <= 1);
                assert!(!is_black(k));
            }
        }
        assert_eq!(key_at(Style::Piano, 1, 0, 1, 40, 36), 0);
        assert_eq!(key_at(Style::Piano, 126, 2, 7, 40, 36), 127);
        assert_eq!(key_at(Style::Piano, 126, 3, 7, 40, 36), 125);
    }

    #[test]
    fn pianokeys190j_lines_between_white_keys() {
        let (mut along, mut through) = (0, 0);
        for key in 60..72 {
            along += i32::from(line_below(key));
            through += i32::from(is_black(key));
        }
        assert_eq!(along, 2);
        assert_eq!(through, 5);
        assert!(line_below(60) && line_below(65));
        assert!(!line_below(62) && !line_below(61) && !line_below(0));
        assert_eq!(upper_part(14), 7);
        assert_eq!(upper_part(7), 3);
    }

    #[test]
    fn pianokeys190oo_fl_style_default() {
        assert_eq!(default_style(), Style::Fl);
        assert!(white_keys_meet(Style::Fl) && white_keys_meet(Style::Piano) && !white_keys_meet(Style::Flat));
        for key in 0..128 {
            for y in 0..14 {
                for x in [0, 35, 36, 50] {
                    assert_eq!(key_at(Style::Fl, key, y, 14, x, 36), key_at(Style::Piano, key, y, 14, x, 36));
                }
            }
        }
        assert_eq!(style_from_int(0), Style::Flat);
        assert_eq!(style_from_int(1), Style::Piano);
        assert_eq!(style_from_int(2), Style::Fl);
        assert_eq!(style_from_int(-1), default_style());
        assert_eq!(style_from_int(7), default_style());
    }
}
