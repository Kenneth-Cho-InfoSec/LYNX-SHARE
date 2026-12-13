//! The sample properties window's keyboard strip ("Select range & offset") and number text: the 128 keys laid out as
//! FL's 1001 px of 75 white keys, black keys over them, the key under a point, the scroll that centres one, and the
//! shortest 15-significant-digit text FL's FloatToStrF shows. Port of the JUCE-free logic of
//! `src/ui/SampleProperties.cpp`; the panel's widgets are host glue.

/// FL's key mask (bit k%12: a black key).
const BLACK_MASK: u32 = 0x54a;

pub fn is_black(key: i32) -> bool {
    ((BLACK_MASK >> (key.rem_euclid(12))) & 1) != 0
}

pub fn white_keys() -> Vec<i32> {
    (0..128).filter(|k| !is_black(*k)).collect()
}

/// FL's 1001 px for the 75 white keys.
pub const KEY_WIDTH: f32 = 1001.0 / 75.0;

/// The black key over the whites before it, 60 % of a white key wide and 60 % tall.
pub fn black_rect(key: i32, height: f32, offset: f32) -> (f32, f32, f32, f32) {
    let w = KEY_WIDTH;
    let whites_before = (0..key).filter(|k| !is_black(*k)).count() as f32;
    (whites_before * w - w * 0.3 + offset, 0.0, w * 0.6, height * 0.6)
}

/// The key under a point (a black key wins over the white under it).
pub fn key_at(x: f32, y: f32, height: f32, offset: f32) -> i32 {
    for key in 0..128 {
        if is_black(key) {
            let (bx, by, bw, bh) = black_rect(key, height, offset);
            if x >= bx && x < bx + bw && y >= by && y < by + bh {
                return key;
            }
        }
    }
    let i = (((x - offset) / KEY_WIDTH).floor() as i32).clamp(0, 74);
    white_keys()[i as usize]
}

/// The scroll that puts `key` in the middle (clamped to the strip).
pub fn centre_offset(key: i32, width: f32) -> f32 {
    let whites_before = (0..key).filter(|k| !is_black(*k)).count() as f32;
    let a = width - 1001.0;
    (width * 0.5 - (whites_before + 0.5) * KEY_WIDTH).clamp(a.min(0.0), a.max(0.0))
}

/// The x of the i-th white key.
pub fn white_x(i: i32, offset: f32) -> f32 {
    i as f32 * KEY_WIDTH + offset
}

/// FL's `FloatToStrF(value, ffGeneral, 15, 0)`: the shortest of 15 significant digits.
pub fn general(v: f64) -> String {
    if v == 0.0 {
        return "0".to_string();
    }
    let text = format!("{:.14e}", v);
    let (mantissa, exponent) = text.split_once('e').unwrap_or((&text, "0"));
    let exp: i32 = exponent.parse().unwrap_or(0);
    let negative = mantissa.starts_with('-');
    let digits: String = mantissa.chars().filter(|c| c.is_ascii_digit()).collect();
    let trimmed = digits.trim_end_matches('0');
    let digits = if trimmed.is_empty() { "0" } else { trimmed };
    let point = exp + 1;
    let mut out = if exp >= -4 && exp < 15 {
        if point <= 0 {
            format!("0.{}{}", "0".repeat((-point) as usize), digits)
        } else if point as usize >= digits.len() {
            digits.to_string() + &"0".repeat(point as usize - digits.len())
        } else {
            format!("{}.{}", &digits[..point as usize], &digits[point as usize..])
        }
    } else {
        let mut text = digits[..1].to_string();
        if digits.len() > 1 {
            text.push('.');
            text.push_str(&digits[1..]);
        }
        text.push_str(&format!("e{}{:02}", if exp < 0 { "-" } else { "+" }, exp.abs()));
        text
    };
    if negative {
        out.insert(0, '-');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn black_keys_follow_the_piano() {
        let black: Vec<i32> = (0..12).filter(|k| is_black(*k)).collect();
        assert_eq!(black, vec![1, 3, 6, 8, 10]);
        assert_eq!(white_keys().len(), 75);
        assert_eq!(white_keys()[0], 0);
        assert_eq!(white_keys().last(), Some(&127));
        assert!(!is_black(-1)); // wraps
        assert!(is_black(-11)); // -11 mod 12 = 1
    }

    #[test]
    fn the_keyboard_geometry_hits_the_right_key() {
        assert_eq!(black_rect(1, 100.0, 0.0).0, KEY_WIDTH * 0.7);
        assert_eq!(white_x(1, 0.0), KEY_WIDTH);
        // first white key
        assert_eq!(key_at(1.0, 80.0, 100.0, 0.0), 0);
        // the second white key
        assert_eq!(key_at(KEY_WIDTH + 1.0, 80.0, 100.0, 0.0), 2);
        // a black key wins over the white below it
        let (bx, _, bw, bh) = black_rect(1, 100.0, 0.0);
        assert_eq!(key_at(bx + bw / 2.0, bh / 2.0, 100.0, 0.0), 1);
        // below the black key: the white
        assert_eq!(key_at(bx + bw / 2.0, bh + 5.0, 100.0, 0.0), 2);
        // clamped at both ends
        assert_eq!(key_at(-1000.0, 10.0, 100.0, 0.0), 0);
        assert_eq!(key_at(100000.0, 10.0, 100.0, 0.0), 127);
    }

    #[test]
    fn centring_scrolls_within_the_strip() {
        assert_eq!(centre_offset(0, 800.0), 0.0); // clamped to 0 at the start
        let mid = centre_offset(60, 800.0);
        assert!(mid < 0.0 && mid >= 800.0 - 1001.0);
        assert!(centre_offset(127, 2000.0) >= 0.0); // a wide strip: clamped into the strip
    }

    #[test]
    fn general_prints_fifteen_significant_digits() {
        assert_eq!(general(0.0), "0");
        assert_eq!(general(44100.0), "44100");
        assert_eq!(general(0.5), "0.5");
        assert_eq!(general(120.0), "120");
        assert_eq!(general(0.0001), "0.0001");
        assert_eq!(general(1.0e-5), "1e-05");
        assert_eq!(general(123456789012345.0), "123456789012345");
        assert_eq!(general(1.0e16), "1e+16");
        assert_eq!(general(-2.5), "-2.5");
    }
}
